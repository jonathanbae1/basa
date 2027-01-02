package dev.basa.android.editor

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.Message
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Sheet
import dev.basa.android.ui.LocalBasaColors
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.attribute.BasicFileAttributes
import java.util.Base64
import java.util.Collections
import java.util.LinkedHashMap
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject

private const val DOWNLOAD_WAIT_MS = 15_000L

@SuppressLint("ViewConstructor")
internal class PlayerWebView(context: Context) : WebView(context) {
    private val disposed = AtomicBoolean(false)

    fun disposeOnce() {
        if (!disposed.compareAndSet(false, true)) return
        try {
            stopLoading()
        } catch (_: Throwable) {
            // The renderer is already gone.
        }
        try {
            webViewClient = WebViewClient()
            webChromeClient = null
            destroy()
        } catch (_: Throwable) {
            // A dead WebView takes no further calls.
        }
    }
}
private val YOUTUBE_ID = Regex("^[A-Za-z0-9_-]{11}$")
private val EMBED_FRAME_ID = Regex("^[A-Za-z0-9_.-]{1,128}$")

internal data class PlayerOverlay(
    val embedId: String,
    val videoId: String,
    val x: Double,
    val y: Double,
    val width: Double,
    val height: Double,
)

internal data class FullscreenPlayer(
    val embedId: String,
    val view: View,
    val callback: WebChromeClient.CustomViewCallback,
)

/**
 * The resources and native services one page visit's editor can use: the private files and embed origins, file
 * picker, image and link-preview fetches, and YouTube player overlays.
 */
internal class MediaServices(
    private val workspace: Workspace,
    private val appContext: Context,
) : EditorServices {
    private val filesToken = randomToken()
    private val embedToken = randomToken()
    override val filesBase: String = "https://$FILES_HOST/$filesToken/"
    override val embedBase: String = "https://$EMBED_HOST/$embedToken/"
    internal val router = ResourceServer(
        root = workspace.root,
        filesToken = filesToken,
        embedToken = embedToken,
        mimeLookup = ::androidMimeType,
    )

    private val importSeq = AtomicInteger(0)
    private val imports: MutableMap<String, Int> = Collections.synchronizedMap(LinkedHashMap())
    private val importActivity = ImportActivity()
    private val uploads = UploadStage(File(appContext.cacheDir, "upload"))
    override val pendingImports: Int get() = imports.size
    override val importRevision: Long get() = importActivity.current
    private val isClosed = AtomicBoolean(false)
    internal val closed: Boolean get() = isClosed.get()
    private val fetchJobs: MutableSet<Job> = Collections.synchronizedSet(mutableSetOf())
    private val parser = LinkPreviewParser()
    private var picker: EditorPicker? = null
    private var hostContextProvider: () -> Context? = { appContext }
    private var noticeCallback: (String) -> Unit = {}

    internal val players = mutableStateMapOf<String, PlayerOverlay>()
    internal var fullscreen by mutableStateOf<FullscreenPlayer?>(null)
        private set

    internal fun attachHost(provider: () -> Context?, notice: (String) -> Unit) {
        hostContextProvider = provider
        noticeCallback = notice
    }

    internal fun attachPicker(picker: EditorPicker) {
        this.picker = picker
    }

    internal fun registerPick(file: File, name: String, mimeType: String): String? =
        router.registerPick(file, name, mimeType)

    internal fun beginImport(generation: Int): String {
        val id = "import-${importSeq.incrementAndGet()}"
        imports[id] = generation
        importActivity.started()
        return id
    }

    override fun endImport(importId: String) {
        uploads.discard(importId)
        if (imports.remove(importId) != null) importActivity.finished()
    }

    internal fun notifyNotice(message: String) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            noticeCallback(message)
        } else {
            workspace.scope.launch(Dispatchers.Main.immediate) { noticeCallback(message) }
        }
    }

    private fun appString(id: Int, vararg args: Any): String =
        if (args.isEmpty()) appContext.getString(id) else appContext.getString(id, *args)

    override fun intercept(request: WebResourceRequest): WebResourceResponse? {
        val uri = request.url
        val host = uri.host?.lowercase()
        if (host != FILES_HOST && host != EMBED_HOST) {
            if (host == EDITOR_HOST || host == PREVIEW_HOST) return null
            val scheme = uri.scheme?.lowercase()
            return when {
                scheme == "https" && !host.isNullOrEmpty() ->
                    if (request.method?.uppercase() in setOf("GET", "HEAD")) null else blockedAssetResponse()
                scheme == "http" -> blockedAssetResponse()
                else -> null
            }
        }
        if (isClosed.get()) return blockedAssetResponse()
        val converted = request.toResourceRequest()
        var served = router.serve(converted)
        val missing = served.missingDownload
        if (missing != null && !isClosed.get()) {
            if (Looper.myLooper() == Looper.getMainLooper()) {
                // An intercepted request should never run on the main thread; if a caller does, do not block it.
                workspace.scope.launch {
                    try {
                        workspace.attachment(missing, download = true, allowMetered = false)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (_: Throwable) {
                        // The file stays absent and the media block reports it as unsynced.
                    }
                }
            } else {
                // WebView calls this off the UI thread: wait boundedly on a separate IO coroutine for an on-demand
                // sync download, then revalidate and serve the file if it arrived.
                val downloaded: File? = runBlocking {
                    try {
                        withTimeoutOrNull(DOWNLOAD_WAIT_MS) {
                            workspace.attachment(missing, download = true, allowMetered = false)
                        }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (_: Throwable) {
                        null
                    }
                }
                if (downloaded != null) served = router.serve(converted)
            }
        }
        if (served.status == 500) {
            workspace.report(IOException(appString(R.string.foundation_preview_failed)))
        }
        return served.toWebResourceResponse()
    }

    override fun allowFrame(uri: Uri): Boolean {
        if (isClosed.get()) return false
        if (uri.scheme?.lowercase() != "https" || uri.host?.lowercase() != EMBED_HOST) return false
        return router.allowsFrame(uri.encodedPath ?: "")
    }

    override fun positionPlayer(body: JSONObject) {
        if (isClosed.get()) return
        val embedId = body.opt("embedId") as? String ?: return
        if (!EMBED_FRAME_ID.matches(embedId)) return
        val playing = body.opt("playing") == true
        val kind = body.opt("kind") as? String
        val videoId = body.opt("videoId") as? String
        val rect = body.optJSONObject("rect")
        val valid = playing &&
            kind == "youtube" &&
            videoId != null && YOUTUBE_ID.matches(videoId) &&
            rect != null &&
            finiteNumber(rect, "x") && finiteNumber(rect, "y") &&
            finiteNumber(rect, "width") && finiteNumber(rect, "height") &&
            rect.optDouble("width", 0.0) > 0.0 && rect.optDouble("height", 0.0) > 0.0
        if (!valid) {
            players.remove(embedId)
            if (fullscreen?.embedId == embedId) hideFullscreen()
            return
        }
        players[embedId] = PlayerOverlay(
            embedId = embedId,
            videoId = videoId!!,
            x = rect!!.optDouble("x"),
            y = rect.optDouble("y"),
            width = rect.optDouble("width"),
            height = rect.optDouble("height"),
        )
    }

    private fun finiteNumber(rect: JSONObject, key: String): Boolean {
        val value = rect.opt(key) as? Number ?: return false
        return value.toDouble().isFinite()
    }

    internal fun showFullscreen(embedId: String, view: View, callback: WebChromeClient.CustomViewCallback) {
        if (isClosed.get()) return
        val current = fullscreen
        if (current != null) {
            if (current.view === view) return
            hideFullscreen()
        }
        (view.parent as? ViewGroup)?.removeView(view)
        fullscreen = FullscreenPlayer(embedId, view, callback)
    }

    internal fun hideFullscreen(invokeCallback: Boolean = true) {
        val current = fullscreen ?: return
        fullscreen = null
        if (!invokeCallback) return
        try {
            current.callback.onCustomViewHidden()
        } catch (_: Exception) {
            // The WebView may already have torn the custom view down; the overlay is gone either way.
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    internal fun createYouTubeView(context: Context, embedId: String, videoId: String): PlayerWebView {
        val view = PlayerWebView(context)
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = false
            databaseEnabled = false
            allowFileAccess = false
            allowContentAccess = false
            @Suppress("DEPRECATION")
            allowFileAccessFromFileURLs = false
            @Suppress("DEPRECATION")
            allowUniversalAccessFromFileURLs = false
            setSupportMultipleWindows(false)
            javaScriptCanOpenWindowsAutomatically = false
            mediaPlaybackRequiresUserGesture = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            builtInZoomControls = false
            displayZoomControls = false
        }
        CookieManager.getInstance().setAcceptThirdPartyCookies(view, false)
        view.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (request.isForMainFrame) return true
                val uri = request.url
                val host = uri.host?.lowercase()
                return !(uri.scheme.equals("https", true) &&
                    (host == "www.youtube-nocookie.com" || host == "youtube-nocookie.com" ||
                        host == "www.youtube.com" || host == "youtube.com"))
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                if (fullscreen?.embedId == embedId) hideFullscreen()
                (view.parent as? ViewGroup)?.removeView(view)
                players.remove(embedId)
                (view as? PlayerWebView)?.disposeOnce()
                return true
            }
        }
        view.webChromeClient = object : WebChromeClient() {
            override fun onPermissionRequest(request: PermissionRequest) {
                request.deny()
            }

            override fun onShowFileChooser(
                view: WebView,
                filePathCallback: ValueCallback<Array<Uri>>,
                fileChooserParams: FileChooserParams,
            ): Boolean = false

            override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: Message): Boolean = false

            override fun onGeolocationPermissionsShowPrompt(origin: String?, callback: GeolocationPermissions.Callback) {
                callback.invoke(origin, false, false)
            }

            override fun onShowCustomView(view: View, callback: CustomViewCallback) {
                showFullscreen(embedId, view, callback)
            }

            override fun onHideCustomView() {
                hideFullscreen(invokeCallback = false)
            }
        }
        val html = """<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
<style>html,body,iframe{border:0;margin:0;width:100%;height:100%;background:transparent}</style>
<iframe allow="autoplay;encrypted-media;fullscreen" referrerpolicy="strict-origin-when-cross-origin"
  src="https://www.youtube-nocookie.com/embed/$videoId?playsinline=1&autoplay=1"></iframe>"""
        view.loadDataWithBaseURL("https://basa.example/", html, "text/html", "utf-8", null)
        return view
    }

    override fun reset() {
        imports.clear()
        importActivity.cleared()
        val work: () -> Unit = {
            players.clear()
            if (fullscreen != null) hideFullscreen()
            router.clearEmbeds()
            router.clearPicks()
            uploads.clear()
            picker?.cancel()
            Unit
        }
        if (Looper.myLooper() == Looper.getMainLooper()) work() else Handler(Looper.getMainLooper()).post(work)
    }

    override fun detachActivity() {
        picker?.detach()
    }

    override fun close() {
        if (!isClosed.compareAndSet(false, true)) return
        imports.clear()
        importActivity.cleared()
        val work: () -> Unit = {
            players.clear()
            if (fullscreen != null) hideFullscreen()
            router.clearEmbeds()
            router.clearPicks()
            uploads.clear()
            picker?.close()
            cancelFetches()
            parser.destroy()
            Unit
        }
        if (Looper.myLooper() == Looper.getMainLooper()) work() else Handler(Looper.getMainLooper()).post(work)
    }

    private fun cancelFetches() {
        val jobs = synchronized(fetchJobs) { fetchJobs.toList() }
        for (job in jobs) job.cancel()
    }

    override suspend fun request(type: String, body: JSONObject, generation: Int, live: () -> Boolean): Any? {
        if (isClosed.get()) throw IOException(appString(R.string.foundation_editor_unavailable))
        val current = { !isClosed.get() && live() }
        return when (type) {
            "fileExists" -> fileExists(body)
            "openHtmlFile" -> openHtmlFile(body, current)
            "getFile" -> getFile(body)
            "copyImage" -> copyImage(body)
            "stageFile" -> stageFile(body, generation)
            "storeFiles" -> storeFiles(body, generation)
            "saveFile" -> {
                saveFile(body, current)
                null
            }
            "openVaultLink" -> openVaultLink(body, current)
            "fetchImage" -> fetchImage(body)
            "fetchLinkPreview" -> fetchLinkPreview(body)
            "embedContent" -> embedContent(body)
            "embedFolder" -> embedFolder(body)
            "pickFiles" -> pickFiles(body, generation)
            "embedFrame" -> {
                positionPlayer(body)
                null
            }
            else -> throw IOException(appString(R.string.foundation_editor_unknown_message, type))
        }
    }

    private suspend fun fileExists(body: JSONObject): JSONObject {
        val path = body.opt("path") as? String ?: return JSONObject().put("ok", false)
        return try {
            workspace.attachment(path, download = true, allowMetered = false)
            JSONObject().put("ok", true)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            JSONObject().put("ok", false)
        }
    }

    private suspend fun openHtmlFile(body: JSONObject, live: () -> Boolean): JSONObject {
        val path = body.opt("path") as? String ?: return JSONObject().put("ok", false)
        val ext = path.substringAfterLast('.', "").lowercase()
        if (ext != "html" && ext != "htm") return JSONObject().put("ok", false)
        return try {
            workspace.attachment(path, download = true, allowMetered = false)
            val accepted = withContext(Dispatchers.Main.immediate) {
                if (workspace.navigator.navigating || !live()) {
                    false
                } else {
                    workspace.navigator.show(Sheet.Document(path))
                    val shown = workspace.navigator.sheet
                    shown is Sheet.Document && shown.path == path
                }
            }
            JSONObject().put("ok", accepted)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            JSONObject().put("ok", false)
        }
    }

    private suspend fun getFile(body: JSONObject): Any? {
        val path = body.opt("fileId") as? String ?: body.opt("path") as? String ?: return null
        return try {
            val file = workspace.attachment(path, download = true, allowMetered = false)
            val (size, created) = withContext(Dispatchers.IO) {
                val createdMs = try {
                    Files.readAttributes(file.toPath(), BasicFileAttributes::class.java).creationTime().toMillis()
                } catch (_: Throwable) {
                    0L
                }
                file.length() to createdMs
            }
            val meta = JSONObject()
                .put("id", path)
                .put("name", file.name)
                .put("type", mimeForFileName(file.name))
                .put("size", size)
                .put("createdAt", created)
            // The bytes are never loaded here: the document-start shim reads them from the files origin.
            JSONObject()
                .put("meta", meta)
                .put("url", router.fileUrl(path))
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            notifyNotice(workspace.message(error))
            null
        }
    }

    private suspend fun copyImage(body: JSONObject): Boolean {
        val path = body.opt("fileId") as? String ?: body.opt("path") as? String ?: return false
        return try {
            val file = workspace.attachment(path, download = true, allowMetered = false)
            val mime = withContext(Dispatchers.IO) {
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeFile(file.path, bounds)
                if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return@withContext null
                var sample = 1
                while (bounds.outWidth / sample > 2048 || bounds.outHeight / sample > 2048) sample *= 2
                val options = BitmapFactory.Options().apply {
                    inSampleSize = sample
                    inPreferredConfig = Bitmap.Config.ARGB_8888
                }
                val decoded = BitmapFactory.decodeFile(file.path, options) ?: return@withContext null
                decoded.recycle()
                bounds.outMimeType?.takeIf { it.isNotBlank() } ?: mimeForFileName(file.name)
            } ?: return false
            val context = hostContextProvider() ?: appContext
            val copy = shareableCopy(context, file)
            withContext(Dispatchers.Main.immediate) {
                val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as? android.content.ClipboardManager
                    ?: throw IOException(appString(R.string.foundation_failure_unavailable))
                val uri = fileProviderUri(context, copy)
                manager.setPrimaryClip(clipForUri(copy.name, mime, uri))
            }
            true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            notifyNotice(workspace.message(error))
            false
        }
    }

    /**
     * Takes one piece of a file the editor is sending. The first piece opens a stage, which counts as an import until
     * `storeFiles` consumes it or the shim reports that it failed, so the page is not left while bytes are still coming.
     */
    private suspend fun stageFile(body: JSONObject, generation: Int): JSONObject {
        val data = body.opt("data") as? String ?: throw IOException(appString(R.string.foundation_editor_malformed))
        val opened = body.opt("stage") as? String
        val stage = opened ?: beginImport(generation)
        try {
            withContext(Dispatchers.IO) {
                if (opened == null) uploads.begin(stage)
                uploads.append(stage, data)
            }
        } catch (error: Throwable) {
            endImport(stage)
            throw error
        }
        return JSONObject().put("stage", stage)
    }

    private suspend fun storeFiles(body: JSONObject, generation: Int): JSONObject {
        val files = body.optJSONArray("files")
        val stages = (0 until (files?.length() ?: 0)).mapNotNull { files?.optJSONObject(it)?.opt("stage") as? String }
        val importId = beginImport(generation)
        try {
            if (files == null) throw IOException(appString(R.string.foundation_editor_malformed))
            val metas = JSONArray()
            for (index in 0 until files.length()) {
                val entry = files.optJSONObject(index) ?: throw IOException(appString(R.string.foundation_editor_malformed))
                val name = entry.opt("name") as? String ?: throw IOException(appString(R.string.foundation_editor_malformed))
                val stage = entry.opt("stage") as? String ?: throw IOException(appString(R.string.foundation_editor_malformed))
                if (!isSingleFileName(name)) throw invalidFile(name)
                val bytes = withContext(Dispatchers.IO) { uploads.file(stage)?.readBytes() } ?: throw invalidFile(name)
                metas.put(workspace.storeAttachment(name, bytes))
                endImport(stage)
            }
            return JSONObject().put("ok", true).put("value", metas)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            // Files already accepted before the failure stay stored; report the failure without deleting or retrying.
            return JSONObject().put("ok", false).put("error", workspace.message(error))
        } finally {
            stages.forEach(::endImport)
            endImport(importId)
        }
    }

    private suspend fun saveFile(body: JSONObject, live: () -> Boolean) {
        val name = body.opt("name") as? String
        // A vault file the editor just read is named by its id, so its bytes are copied here instead of sent back.
        val fileId = body.opt("fileId") as? String
        val encoded = body.opt("data") as? String
        val mimeType = (body.opt("mimeType") as? String)?.takeIf { it.isNotBlank() }
        try {
            if (name == null || !isSingleFileName(name)) throw invalidFile(name.orEmpty())
            if (fileId == null && (encoded == null || encoded.length.toLong() > maxEncodedLength())) throw invalidFile(name)
            val context = hostContextProvider() ?: appContext
            val file = if (fileId != null) {
                val source = workspace.attachment(fileId, download = true, allowMetered = false)
                shareableCopy(context, source, sanitizeFileName(name, context.getString(R.string.foundation_page)))
            } else {
                withContext(Dispatchers.IO) {
                    val bytes = decodeBase64(encoded!!, name)
                    val target = File(freshShareDir(context), sanitizeFileName(name, context.getString(R.string.foundation_page)))
                    try {
                        target.writeBytes(bytes)
                    } catch (error: Throwable) {
                        target.delete()
                        throw error
                    }
                    target
                }
            }
            if (!live()) return
            FileExchange.shareFile(context, file, mimeType ?: mimeForFileName(file.name))
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            throw error
        }
    }

    private suspend fun openVaultLink(body: JSONObject, live: () -> Boolean): Boolean {
        val href = body.opt("href") as? String ?: return false
        val pagePath = body.opt("pagePath") as? String
        val decoded = percentDecode(href) ?: return false
        if (decoded.contains(':') || decoded.contains('\u0000')) return false
        val key = normalizeVaultLink(decoded, pagePath) ?: return false
        val page = withContext(Dispatchers.Main.immediate) {
            workspace.pages.firstOrNull { it.path == key }
        }
        if (page != null) {
            return withContext(Dispatchers.Main.immediate) {
                if (!live()) return@withContext false
                workspace.navigator.open(page.id)
                true
            }
        }
        return try {
            workspace.attachment(key, download = true, allowMetered = false)
            withContext(Dispatchers.Main.immediate) {
                if (workspace.navigator.navigating || !live()) return@withContext false
                workspace.navigator.show(Sheet.Document(key))
                workspace.navigator.sheet is Sheet.Document
            }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            false
        }
    }

    private fun normalizeVaultLink(decoded: String, pagePath: String?): String? {
        if (decoded.isEmpty() || decoded.contains('\\')) return null
        val segments = ArrayList<String>()
        if (!decoded.startsWith('/')) {
            val base = pagePath.orEmpty().split('/').dropLast(1)
            for (segment in base) {
                when (segment) {
                    "", "." -> Unit
                    ".." -> if (segments.isEmpty()) return null else segments.removeAt(segments.lastIndex)
                    else -> segments.add(segment)
                }
            }
        }
        for (part in decoded.split('/')) {
            when (part) {
                "", "." -> Unit
                ".." -> if (segments.isEmpty()) return null else segments.removeAt(segments.lastIndex)
                else -> segments.add(part)
            }
        }
        if (segments.isEmpty()) return null
        return segments.joinToString("/")
    }

    private suspend fun fetchImage(body: JSONObject): Any? {
        val raw = body.opt("url") as? String ?: return null
        val url = EditorFetch.parseUrl(raw) ?: return null
        return tracked {
            val target = File(appContext.cacheDir, "pick/${UUID.randomUUID()}/image")
            var served = false
            try {
                val mime = withContext(Dispatchers.IO) {
                    target.parentFile?.mkdirs()
                    EditorFetch.fetchImage(url, target)
                } ?: return@tracked null
                // The shim reads the image from this one-shot address instead of receiving it as text.
                val address = registerPick(target, "image", mime) ?: return@tracked null
                served = true
                JSONObject().put("type", mime).put("url", address)
            } finally {
                if (!served) target.delete()
            }
        }
    }

    private suspend fun fetchLinkPreview(body: JSONObject): Any? {
        val raw = body.opt("url") as? String ?: return null
        val url = EditorFetch.parseUrl(raw) ?: return null
        return tracked {
            val html = withContext(Dispatchers.IO) { EditorFetch.fetchHtml(url) } ?: return@tracked null
            val context = hostContextProvider() ?: appContext
            withContext(Dispatchers.Main.immediate) { parser.parse(context, html) }
        }
    }

    private suspend fun <T> tracked(block: suspend () -> T): T {
        val job = currentCoroutineContext()[Job]
        if (job != null) fetchJobs.add(job)
        try {
            return block()
        } finally {
            if (job != null) fetchJobs.remove(job)
        }
    }

    private fun embedContent(body: JSONObject): JSONObject {
        val id = body.opt("embedId") as? String ?: return JSONObject().put("ok", false)
        val html = body.opt("html") as? String ?: return JSONObject().put("ok", false)
        return JSONObject().put("ok", router.registerEmbedContent(id, html))
    }

    private suspend fun embedFolder(body: JSONObject): JSONObject {
        val id = body.opt("embedId") as? String ?: return JSONObject().put("ok", false)
        val folder = body.opt("folder") as? String ?: return JSONObject().put("ok", false)
        val ok = withContext(Dispatchers.IO) { router.registerEmbedFolder(id, folder) }
        return JSONObject().put("ok", ok)
    }

    private suspend fun pickFiles(body: JSONObject, generation: Int): JSONArray {
        val picker = picker ?: return JSONArray()
        val accept = (body.opt("accept") as? String)?.take(1024) ?: ""
        val multiple = body.opt("multiple") == true
        val rawCapture = body.opt("capture")
        // The document-start shim sends the input's capture attribute value (an empty string for a bare attribute)
        // or false when the input has no capture attribute.
        val capture = rawCapture == true || rawCapture is String
        return picker.pick(accept, multiple, capture, generation)
    }

    private fun invalidFile(name: String): IOException =
        IOException(appString(R.string.foundation_failure_invalid_argument, name.ifEmpty { appString(R.string.foundation_page) }))

    private fun maxEncodedLength(): Long = ((MAX_ATTACHMENT_BYTES + 2L) / 3L) * 4L

    private fun decodeBase64(encoded: String, name: String): ByteArray {
        if (encoded.length.toLong() > maxEncodedLength()) throw invalidFile(name)
        if (encoded.length % 4 != 0) throw invalidFile(name)
        var padding = 0
        if (encoded.endsWith("==")) padding = 2 else if (encoded.endsWith("=")) padding = 1
        val bodyEnd = encoded.length - padding
        for (index in 0 until bodyEnd) {
            val c = encoded[index]
            val ok = c in 'A'..'Z' || c in 'a'..'z' || c in '0'..'9' || c == '+' || c == '/'
            if (!ok) throw invalidFile(name)
        }
        for (index in bodyEnd until encoded.length) {
            if (encoded[index] != '=') throw invalidFile(name)
        }
        val decodedLength = (encoded.length.toLong() / 4L) * 3L - padding.toLong()
        if (decodedLength > MAX_ATTACHMENT_BYTES) throw invalidFile(name)
        return try {
            Base64.getDecoder().decode(encoded)
        } catch (_: IllegalArgumentException) {
            throw invalidFile(name)
        }
    }
}

@Composable
fun rememberEditorServices(workspace: Workspace, visitId: String, onNotice: (String) -> Unit): EditorServices {
    val context = LocalContext.current
    val appContext = context.applicationContext
    val services = remember(workspace, visitId) { MediaServices(workspace, appContext) }
    val latestContext = rememberUpdatedState(context)
    val latestNotice = rememberUpdatedState(onNotice)
    val picker = remember(services) {
        EditorPicker(
            contextProvider = { latestContext.value },
            notice = { message -> services.notifyNotice(message) },
            message = { error -> workspace.message(error) },
            registerPick = { file, name, mime -> services.registerPick(file, name, mime) },
            beginImport = { generation -> services.beginImport(generation) },
            endImport = { importId -> services.endImport(importId) },
        )
    }
    val pickLauncher = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        picker.onActivityResult(result.resultCode, result.data)
    }
    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        picker.onPermissionResult(granted)
    }
    SideEffect {
        services.attachHost({ latestContext.value }, { message -> latestNotice.value(message) })
        services.attachPicker(picker)
        picker.attach({ intent -> pickLauncher.launch(intent) }, { permission -> permissionLauncher.launch(permission) })
    }
    DisposableEffect(services) {
        onDispose { services.detachActivity() }
    }
    return services
}

@Composable
fun EditorMediaLayer(services: EditorServices, modifier: Modifier = Modifier) {
    val media = services as? MediaServices ?: return
    val colors = LocalBasaColors.current
    val density = LocalDensity.current
    val fullscreen = media.fullscreen
    Box(modifier.fillMaxSize().clipToBounds()) {
        for (player in media.players.values) {
            key(player.embedId, player.videoId) {
                Box(
                    modifier = Modifier
                        .offset {
                            androidx.compose.ui.unit.IntOffset(
                                (player.x * density.density).roundToInt(),
                                (player.y * density.density).roundToInt(),
                            )
                        }
                        .size(player.width.dp, player.height.dp),
                ) {
                    AndroidView(
                        factory = { viewContext -> media.createYouTubeView(viewContext, player.embedId, player.videoId) },
                        onRelease = { view -> view.disposeOnce() },
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
        }
        if (fullscreen != null) {
            BackHandler { media.hideFullscreen() }
            key(fullscreen.embedId) {
                AndroidView(
                    factory = { viewContext ->
                        android.widget.FrameLayout(viewContext).apply {
                            setBackgroundColor(if (colors.dark) colors.card.toArgb() else colors.ink.toArgb())
                            (fullscreen.view.parent as? ViewGroup)?.removeView(fullscreen.view)
                            addView(
                                fullscreen.view,
                                android.widget.FrameLayout.LayoutParams(
                                    ViewGroup.LayoutParams.MATCH_PARENT,
                                    ViewGroup.LayoutParams.MATCH_PARENT,
                                ),
                            )
                        }
                    },
                    onRelease = { container -> container.removeAllViews() },
                    modifier = Modifier.fillMaxSize(),
                )
            }
        }
    }
}
