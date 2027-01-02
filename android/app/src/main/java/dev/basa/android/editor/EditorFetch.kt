package dev.basa.android.editor

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.security.NetworkSecurityPolicy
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
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.OutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import kotlin.coroutines.resume
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject
import org.json.JSONTokener

/**
 * The small ephemeral HTTP client behind image and link-preview fetches. Only the requested URL is fetched, with no
 * cookies, credentials, app token or referrer, and every redirect hop is revalidated before it is followed.
 */
internal object EditorFetch {
    // A remote image is decoded in the editor's renderer, so it is held to a size a phone can decode.
    const val IMAGE_LIMIT_BYTES: Long = 32L * 1024L * 1024L
    const val HTML_LIMIT_BYTES: Long = 512L * 1024L
    const val IMAGE_TIMEOUT_MS: Long = 30_000L
    const val HTML_TIMEOUT_MS: Long = 5_000L
    private const val MAX_REDIRECTS = 5

    fun parseUrl(raw: String): URL? {
        val uri = try {
            URI(raw)
        } catch (_: Exception) {
            return null
        }
        if (!uri.isAbsolute) return null
        val scheme = uri.scheme?.lowercase() ?: return null
        if (scheme != "http" && scheme != "https") return null
        if (uri.host.isNullOrEmpty()) return null
        if (uri.rawUserInfo != null) return null
        return try {
            uri.toURL()
        } catch (_: Exception) {
            null
        }
    }

    fun allowed(url: URL): Boolean {
        val scheme = url.protocol?.lowercase() ?: return false
        if (scheme != "http" && scheme != "https") return false
        if (url.host.isNullOrEmpty()) return false
        if (url.userInfo != null) return false
        return true
    }

    /** Streams the image at `url` into `target` and answers its type; on failure `target` is removed. */
    fun fetchImage(url: URL, target: File): String? {
        var mime: String? = null
        try {
            mime = fetch(url, IMAGE_TIMEOUT_MS, IMAGE_LIMIT_BYTES, image = true) { target.outputStream() }
        } finally {
            if (mime == null) target.delete()
        }
        return mime
    }

    fun fetchHtml(url: URL): String? {
        val output = ByteArrayOutputStream()
        fetch(url, HTML_TIMEOUT_MS, HTML_LIMIT_BYTES, image = false) { output } ?: return null
        return String(output.toByteArray(), Charsets.UTF_8)
    }

    /** Writes the body of the final 2xx answer into `sink` and answers its type, or null when it was refused. */
    private fun fetch(url: URL, timeoutMs: Long, limit: Long, image: Boolean, sink: () -> OutputStream): String? {
        if (!allowed(url)) return null
        val deadline = System.nanoTime() + timeoutMs * 1_000_000L
        var current = url
        var hops = 0
        while (true) {
            if (!allowed(current)) return null
            if (current.protocol.equals("http", true)) {
                val host = current.host ?: return null
                if (!NetworkSecurityPolicy.getInstance().isCleartextTrafficPermitted(host)) return null
            }
            val remainingNanos = deadline - System.nanoTime()
            if (remainingNanos <= 0L) return null
            val remainingMs = (remainingNanos / 1_000_000L).coerceAtLeast(1L)
            var connection: HttpURLConnection? = null
            try {
                connection = current.openConnection() as? HttpURLConnection ?: return null
                connection.requestMethod = "GET"
                connection.instanceFollowRedirects = false
                connection.useCaches = false
                connection.connectTimeout = minOf(remainingMs, 15_000L).toInt().coerceAtLeast(1)
                connection.readTimeout = minOf(remainingMs, timeoutMs).toInt().coerceAtLeast(1)
                connection.connect()
                val code = connection.responseCode
                if (code in 300..399) {
                    val location = connection.getHeaderField("Location") ?: return null
                    if (hopped(hops)) return null
                    hops += 1
                    val resolved = try {
                        URL(current, location)
                    } catch (_: Exception) {
                        return null
                    }
                    val next = parseUrl(resolved.toString()) ?: return null
                    current = next
                    continue
                }
                if (code !in 200..299) return null
                val mime = connection.contentType?.substringBefore(';')?.trim()?.lowercase() ?: return null
                if (image) {
                    if (!mime.startsWith("image/")) return null
                } else if (mime != "text/html") {
                    return null
                }
                val declared = connection.contentLengthLong
                if (image && declared >= limit) return null
                val input = connection.inputStream ?: return null
                val buffer = ByteArray(16 * 1024)
                var total = 0L
                input.use { stream ->
                    sink().use { output ->
                        while (true) {
                            if (System.nanoTime() >= deadline) return null
                            val remainingBytes = limit - total
                            if (remainingBytes <= 0L) {
                                if (image) return null
                                break
                            }
                            val want = if (image) buffer.size else minOf(buffer.size.toLong(), remainingBytes).toInt()
                            val read = stream.read(buffer, 0, want)
                            if (read < 0) break
                            output.write(buffer, 0, read)
                            total += read
                            if (image && total >= limit) return null
                        }
                    }
                }
                return mime
            } catch (_: IOException) {
                return null
            } catch (_: SecurityException) {
                return null
            } catch (_: IllegalArgumentException) {
                return null
            } finally {
                connection?.disconnect()
            }
        }
    }

    private fun hopped(hops: Int): Boolean = hops >= MAX_REDIRECTS
}

/**
 * Extracts title and description from HTML inside an inert `<template>` in a throwaway web view with every network
 * request blocked. The fetched markup is passed as a JSON-quoted string, never as script or document markup.
 */
internal class LinkPreviewParser {
    private val lock = Mutex()
    private var view: WebView? = null
    private var loaded = false
    private var loading: CompletableDeferred<Unit>? = null

    suspend fun parse(context: Context, html: String): JSONObject? = withContext(Dispatchers.Main.immediate) {
        lock.withLock {
            val target = ensureView(context) ?: return@withLock null
            if (!loaded) {
                val ready = try {
                    withTimeoutOrNull(4_000L) { loading?.await() }
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Throwable) {
                    return@withLock null
                }
                if (ready == null || view !== target) return@withLock null
            }
            val script = EditorFetchJs.previewScript(html)
            val result = withTimeoutOrNull(2_000L) {
                suspendCancellableCoroutine<String?> { continuation ->
                    try {
                        target.evaluateJavascript(script) { value ->
                            if (continuation.isActive) continuation.resume(value)
                        }
                    } catch (_: Throwable) {
                        if (continuation.isActive) continuation.resume(null)
                    }
                }
            } ?: return@withLock null
            if (view !== target) return@withLock null
            val parsed = try {
                JSONTokener(result).nextValue() as? JSONObject
            } catch (_: Exception) {
                null
            } ?: return@withLock null
            JSONObject()
                .put("title", (parsed.opt("title") as? String) ?: JSONObject.NULL)
                .put("description", (parsed.opt("description") as? String) ?: JSONObject.NULL)
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun ensureView(context: Context): WebView? {
        view?.let { return it }
        val webView = WebView(context)
        webView.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = false
            databaseEnabled = false
            allowFileAccess = false
            allowContentAccess = false
            blockNetworkLoads = true
            loadsImagesAutomatically = false
            setSupportMultipleWindows(false)
            javaScriptCanOpenWindowsAutomatically = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            builtInZoomControls = false
            displayZoomControls = false
        }
        CookieManager.getInstance().setAcceptThirdPartyCookies(webView, false)
        webView.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                val scheme = request.url.scheme?.lowercase()
                if (scheme != "http" && scheme != "https") return null
                return blockedAssetResponse()
            }

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean = true

            override fun onPageFinished(view: WebView, url: String?) {
                loaded = true
                loading?.complete(Unit)
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                if (this@LinkPreviewParser.view === view) {
                    this@LinkPreviewParser.view = null
                    loaded = false
                    val pending = loading
                    loading = null
                    if (pending?.isActive == true) {
                        pending.completeExceptionally(IOException("the preview renderer stopped"))
                    }
                }
                (view.parent as? ViewGroup)?.removeView(view)
                dispose(view)
                return true
            }
        }
        webView.webChromeClient = object : WebChromeClient() {
            override fun onPermissionRequest(request: PermissionRequest) {
                request.deny()
            }

            override fun onShowFileChooser(
                view: WebView,
                filePathCallback: ValueCallback<Array<Uri>>,
                fileChooserParams: FileChooserParams,
            ): Boolean = false

            override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: android.os.Message): Boolean = false

            override fun onGeolocationPermissionsShowPrompt(origin: String?, callback: GeolocationPermissions.Callback) {
                callback.invoke(origin, false, false)
            }
        }
        loading = CompletableDeferred()
        loaded = false
        view = webView
        webView.loadDataWithBaseURL(
            null,
            "<!doctype html><html><head><meta charset=\"utf-8\"><title></title></head><body></body></html>",
            "text/html",
            "utf-8",
            null,
        )
        return webView
    }

    private fun dispose(target: WebView) {
        try {
            target.stopLoading()
        } catch (_: Throwable) {
            // The renderer is already gone.
        }
        try {
            target.webViewClient = WebViewClient()
            target.webChromeClient = null
            target.destroy()
        } catch (_: Throwable) {
            // A dead WebView takes no further calls.
        }
    }

    fun destroy() {
        val target = view ?: return
        view = null
        loaded = false
        val pending = loading
        loading = null
        if (pending?.isActive == true) {
            pending.completeExceptionally(IOException("the preview was closed"))
        }
        dispose(target)
    }
}

private object EditorFetchJs {
    private const val PREFIX = "(function () {\n  var source = "
    private const val SUFFIX = """;
  var template = document.createElement('template');
  template.innerHTML = source;
  var root = template.content;
  function meta(key) {
    var element = root.querySelector('meta[property="' + key + '" i],meta[name="' + key + '" i]');
    return element ? element.getAttribute('content') : null;
  }
  function clean(value) {
    if (value === null || value === undefined) return null;
    var text = String(value).trim().replace(/\s+/g, ' ').slice(0, 300);
    return text || null;
  }
  var titleElement = root.querySelector('title');
  return {
    title: clean(meta('og:title')) || clean(titleElement ? titleElement.textContent : null),
    description: clean(meta('og:description')) || clean(meta('description'))
  };
})()"""

    fun previewScript(html: String): String {
        val quoted = JSONObject.quote(html)
            .replace("\u2028", "\\u2028")
            .replace("\u2029", "\\u2029")
        return PREFIX + quoted + SUFFIX
    }
}

internal fun blockedAssetResponse(): WebResourceResponse = WebResourceResponse(
    "text/plain",
    "utf-8",
    403,
    "Forbidden",
    mapOf("Content-Length" to "0", "X-Content-Type-Options" to "nosniff", "Cache-Control" to "no-store"),
    ByteArrayInputStream(ByteArray(0)),
)
