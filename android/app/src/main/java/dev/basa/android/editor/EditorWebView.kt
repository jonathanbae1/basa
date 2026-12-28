package dev.basa.android.editor

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.view.ViewGroup
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewCompat
import dev.basa.android.R
import java.io.IOException
import org.json.JSONObject
import org.json.JSONTokener

/**
 * The web view the page editor runs in (spec/BRIDGE.md). The editor is served from the app's assets on an https origin that
 * exists only inside this web view: `.invalid` never resolves, so nothing here can reach a real server.
 */
@SuppressLint("ViewConstructor", "SetJavaScriptEnabled")
class EditorWebView(
    context: Context,
    private val listener: Listener,
    private val services: EditorServices?,
    private val preview: Boolean = false,
) : WebView(context) {
    interface Listener {
        /** The editor can take messages, or the reason it did not start. */
        fun started(error: String?)

        /** A message of the editor. `reply` is called once, with the answer or the reason there is none. */
        fun received(message: JSONObject, reply: (Any?, String?) -> Unit)

        /** The answer to `send`. */
        fun answered(id: Int, value: Any?, error: String?)

        fun processLost()
    }

    private val host = if (preview) "preview.basa.invalid" else "editor.basa.invalid"
    private val origin = "https://$host"
    private var editor: JavaScriptReplyProxy? = null

    init {
        // A web view that wraps its content lays the page out with a height of 0: `height: 100%` has nothing to fill, the page
        // is scrolled out of sight, and each key of a Hangul syllable ends the composition.
        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.textZoom = 100
        setBackgroundColor(context.getColor(R.color.canvas))
        webViewClient = Client()
        WebViewCompat.addWebMessageListener(this, "basaHost", setOf(origin)) { _, message, messageOrigin, mainFrame, proxy ->
            val text = message.data
            if (mainFrame && messageOrigin.toString() == origin && text != null) {
                editor = proxy
                receive(JSONObject(text), proxy)
            }
        }
        val loadError = JSONObject.quote(context.getString(R.string.foundation_editor_unavailable))
        WebViewCompat.addDocumentStartJavaScript(
            this,
            SHIM.replace("__ORIGIN__", origin).replace("__LOAD_ERROR__", loadError),
            setOf(origin),
        )
        loadUrl("$origin/index.html")
    }

    /** Hands `message` to the editor; `answered` follows with the same `id`. */
    fun send(id: Int, message: JSONObject) {
        val proxy = editor ?: return listener.answered(id, null, context.getString(R.string.foundation_editor_unavailable))
        proxy.postMessage(JSONObject().put("kind", "message").put("id", id).put("body", message).toString())
    }

    private fun receive(envelope: JSONObject, proxy: JavaScriptReplyProxy) {
        when (envelope.getString("kind")) {
            "started" -> listener.started(envelope.optString("error").ifEmpty { null })
            "answer" -> listener.answered(
                envelope.getInt("id"),
                envelope.opt("value").takeUnless { it == JSONObject.NULL },
                envelope.optString("error").ifEmpty { null },
            )
            "message" -> {
                val id = envelope.getInt("id")
                val body = envelope.opt("body") as? JSONObject
                val answer = { value: Any?, error: String? ->
                    val message = JSONObject().put("kind", "answer").put("id", id).put("value", value ?: JSONObject.NULL)
                    if (error != null) message.put("error", error)
                    proxy.postMessage(message.toString())
                }
                if (body?.opt("type") is String) {
                    listener.received(body, answer)
                } else {
                    answer(null, context.getString(R.string.foundation_editor_malformed))
                }
            }
        }
    }

    private inner class Client : WebViewClient() {
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
            if (request.url.host != host) return null
            services?.intercept(request)?.let { return it }
            return asset(request.url) ?: WebResourceResponse("text/plain", "utf-8", 404, "Not Found", emptyMap(), java.io.ByteArrayInputStream(ByteArray(0)))
        }

        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            if (request.isForMainFrame) return true
            return services?.allowFrame(request.url) != true
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            editor = null
            listener.processLost()
            return true
        }
    }

    private fun asset(url: Uri): WebResourceResponse? {
        val path = url.path?.trimStart('/').orEmpty()
        if (path.split('/').any { it == ".." }) return null
        val stream = try {
            context.assets.open("editor/$path")
        } catch (_: IOException) {
            return null
        }
        val type = TYPES[path.substringAfterLast('.')] ?: "application/octet-stream"
        return WebResourceResponse(
            type,
            if (type.startsWith("text/")) "utf-8" else null,
            200,
            "OK",
            mapOf("Content-Security-Policy" to CSP),
            stream,
        )
    }

    private companion object {
        val TYPES = mapOf(
            "html" to "text/html", "js" to "text/javascript", "css" to "text/css", "json" to "application/json",
            "wasm" to "application/wasm", "woff2" to "font/woff2", "svg" to "image/svg+xml", "png" to "image/png", "webp" to "image/webp",
        )

        val CSP = listOf(
            "default-src 'self'", "script-src 'self' 'wasm-unsafe-eval'", "style-src 'self' 'unsafe-inline'",
            "img-src 'self' data: blob: https:", "font-src 'self' data:", "connect-src 'self'", "object-src 'none'",
            "base-uri 'none'", "form-action 'none'",
        ).joinToString("; ")

        /**
         * Gives the editor the `window.webkit.messageHandlers.basa` it posts to, answering with a promise, and hands it the
         * app's messages once it has started. Both directions share the `basaHost` channel.
         */
        const val SHIM = """(function () {
  if (window !== window.top || !window.basaHost) return;
  var ORIGIN = '__ORIGIN__';
  var LOAD_ERROR = __LOAD_ERROR__;
  var host = window.basaHost, pending = new Map(), seq = 0;
  function post(message) { host.postMessage(JSON.stringify(message)); }
  function text(error) { return String((error && error.message) || error || 'Unknown error'); }
  host.onmessage = function (event) {
    var message = JSON.parse(event.data);
    if (message.kind === 'answer') {
      var waiting = pending.get(message.id);
      pending.delete(message.id);
      if (!waiting) return;
      if (message.error) waiting.reject(new Error(message.error)); else waiting.resolve(message.value);
      return;
    }
    Promise.resolve().then(function () { return window.basa.receive(message.body); }).then(
      function (value) { post({ kind: 'answer', id: message.id, value: value === undefined ? null : value }); },
      function (error) { post({ kind: 'answer', id: message.id, error: text(error) }); });
  };
  var basa = { postMessage: function (body) {
    return new Promise(function (resolve, reject) {
      var id = ++seq;
      pending.set(id, { resolve: resolve, reject: reject });
      post({ kind: 'message', id: id, body: body });
    });
  } };
  Object.defineProperty(window, 'webkit', { value: { messageHandlers: { basa: basa } }, configurable: false });
  function start() {
    return Promise.resolve(window.basaStartup).then(function () {
      if (window.basa) return post({ kind: 'started' });
      var root = document.getElementById('root');
      post({ kind: 'started', error: (root && root.textContent) || LOAD_ERROR });
    }, function (error) { post({ kind: 'started', error: text(error) }); });
  }
  window.addEventListener('load', function () {
    if (window.basa || window.basaStartup) return start();
    var timer = setTimeout(start, 8000);
    window.addEventListener('basa-started', function () { clearTimeout(timer); start(); }, { once: true });
  });
})();"""
    }
}

/** A JSON object the Rust core returned as text. */
fun editorObject(json: String): JSONObject = JSONTokener(json).nextValue() as JSONObject
