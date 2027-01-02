package dev.basa.android.editor

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Message
import android.view.ViewGroup
import android.webkit.ConsoleMessage
import android.webkit.GeolocationPermissions
import android.webkit.PermissionRequest
import android.webkit.ValueCallback
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.core.content.ContextCompat
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import dev.basa.android.R
import dev.basa.android.app.BasaApplication
import java.io.ByteArrayInputStream
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean
import org.json.JSONObject
import org.json.JSONTokener

/**
 * The web view the page editor runs in (spec/BRIDGE.md). The editor is served from the app's assets on an https origin
 * that exists only inside this web view: `.invalid` never resolves, so nothing here can reach a real server.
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
        fun started(source: EditorWebView, error: String?)

        /** A message of the editor. `reply` is called once, with the answer or the reason there is none. */
        fun received(source: EditorWebView, message: JSONObject, reply: (Any?, String?) -> Unit)

        /** The answer to `send`. */
        fun answered(source: EditorWebView, id: Int, value: Any?, error: String?)

        fun processLost(source: EditorWebView)
    }

    private val host = if (preview) "preview.basa.invalid" else "editor.basa.invalid"
    private val origin = "https://$host"
    private val indexUrl = "$origin/index.html"
    private var editor: JavaScriptReplyProxy? = null
    private var startedSent = false
    private var mainApproved = false

    init {
        // A web view that wraps its content lays the page out with a height of 0: `height: 100%` has nothing to fill, the page
        // is scrolled out of sight, and each key of a Hangul syllable ends the composition.
        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        setBackgroundColor(context.getColor(R.color.canvas))
        val supported = WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) &&
            WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)
        if (!supported) {
            post { listener.started(this, context.getString(R.string.foundation_editor_unavailable)) }
        } else {
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = !preview
        settings.databaseEnabled = !preview
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        settings.javaScriptCanOpenWindowsAutomatically = false
        settings.setSupportMultipleWindows(false)
        settings.setGeolocationEnabled(false)
        settings.textZoom = 100
        if (preview) settings.cacheMode = WebSettings.LOAD_NO_CACHE
        webViewClient = Client()
        webChromeClient = Chrome()
        setDownloadListener { _, _, _, _, _ -> }
        WebViewCompat.addWebMessageListener(this, "basaHost", setOf(origin)) { _, message, messageOrigin, mainFrame, proxy ->
            if (!mainFrame || messageOrigin?.toString() != origin) return@addWebMessageListener
            editor = proxy
            val text = message.data ?: return@addWebMessageListener
            receive(text, proxy)
        }
        val loadError = JSONObject.quote(context.getString(R.string.foundation_editor_unavailable))
        val bases = services?.let { active ->
            val files = JSONObject.quote(active.filesBase)
            val embed = JSONObject.quote(active.embedBase)
            "Object.defineProperty(window, 'basaResourceBases', { value: Object.freeze({ files: $files, embed: $embed }), configurable: false, writable: false });"
        }.orEmpty()
        WebViewCompat.addDocumentStartJavaScript(
            this,
            SHIM
                .replace("__ORIGIN__", origin)
                .replace("__LOAD_ERROR__", loadError)
                .replace("__RESOURCE_BASES__", bases)
                .replace("__PREVIEW__", if (preview) "true" else "false"),
            setOf(origin),
        )
        loadUrl(indexUrl)
        }
    }

    /** Hands `message` to the editor; `answered` follows with the same `id`. */
    fun send(id: Int, message: JSONObject) {
        val proxy = editor
        if (proxy == null) {
            listener.answered(this, id, null, context.getString(R.string.foundation_editor_unavailable))
            return
        }
        try {
            proxy.postMessage(JSONObject().put("kind", "message").put("id", id).put("body", message).toString())
        } catch (_: Throwable) {
            listener.answered(this, id, null, context.getString(R.string.foundation_editor_unavailable))
        }
    }

    private fun receive(text: String, proxy: JavaScriptReplyProxy) {
        val envelope = try {
            JSONObject(text)
        } catch (_: Exception) {
            return
        }
        try {
            when (envelope.optString("kind")) {
                "started" -> {
                    if (startedSent) return
                    startedSent = true
                    val error = envelope.opt("error") as? String
                    listener.started(this@EditorWebView, error?.ifEmpty { null })
                }
                "answer" -> {
                    val id = envelope.optInt("id", Int.MIN_VALUE)
                    if (id == Int.MIN_VALUE) return
                    listener.answered(
                        this@EditorWebView,
                        id,
                        envelope.opt("value").takeUnless { it == JSONObject.NULL },
                        envelope.opt("error") as? String,
                    )
                }
                "message" -> {
                    val id = envelope.optInt("id", Int.MIN_VALUE)
                    if (id == Int.MIN_VALUE) return
                    val answered = AtomicBoolean(false)
                    val reply = { value: Any?, error: String? ->
                        if (answered.compareAndSet(false, true)) {
                            val body = JSONObject()
                                .put("kind", "answer")
                                .put("id", id)
                                .put("value", value ?: JSONObject.NULL)
                            if (error != null) body.put("error", error)
                            try {
                                proxy.postMessage(body.toString())
                            } catch (_: Throwable) {
                                // The web view is going away; no one is left to read the answer.
                            }
                        }
                    }
                    val body = envelope.opt("body") as? JSONObject
                    if (body != null && body.opt("type") is String) {
                        listener.received(this@EditorWebView, body, reply)
                    } else {
                        reply(null, context.getString(R.string.foundation_editor_malformed))
                    }
                }
            }
        } catch (_: Exception) {
            // A malformed envelope is dropped; malformed editor messages are refused by their handler.
        }
    }

    private fun isOwnOrigin(url: Uri): Boolean {
        if (!url.scheme.equals("https", ignoreCase = true)) return false
        if (!url.host.equals(host, ignoreCase = true)) return false
        if (url.userInfo != null) return false
        val port = url.port
        return port == -1 || port == 443
    }

    private fun emptyResponse(code: Int, reason: String): WebResourceResponse = WebResourceResponse(
        "text/plain",
        "utf-8",
        code,
        reason,
        mapOf("Cache-Control" to "no-store", "X-Content-Type-Options" to "nosniff"),
        ByteArrayInputStream(ByteArray(0)),
    )

    private inner class Client : WebViewClient() {
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
            try {
                services?.intercept(request)?.let { return it }
            } catch (_: Throwable) {
                return emptyResponse(500, "Internal Server Error")
            }
            val url = request.url
            if (!isOwnOrigin(url)) {
                return if (preview) emptyResponse(403, "Forbidden") else null
            }
            return try {
                editorAsset(context, request, preview)
            } catch (_: Throwable) {
                emptyResponse(500, "Internal Server Error")
            }
        }

        override fun onPageStarted(view: WebView, url: String?, favicon: android.graphics.Bitmap?) {
            if (url == indexUrl && !mainApproved) mainApproved = true
        }

        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val url = request.url
            if (request.isForMainFrame) {
                return !(!mainApproved && url.toString() == indexUrl)
            }
            if (url.toString() == "about:blank") return false
            return services?.allowFrame(url) != true
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (request.isForMainFrame) failStart()
        }

        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
            if (request.isForMainFrame) failStart()
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            editor = null
            startedSent = true
            (view.parent as? ViewGroup)?.removeView(view)
            view.destroy()
            listener.processLost(this@EditorWebView)
            return true
        }
    }

    private fun failStart() {
        if (startedSent) return
        startedSent = true
        listener.started(this, context.getString(R.string.foundation_editor_unavailable))
    }

    private inner class Chrome : WebChromeClient() {
        override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: Message): Boolean = false

        override fun onShowFileChooser(
            view: WebView?,
            filePathCallback: ValueCallback<Array<Uri>>?,
            fileChooserParams: FileChooserParams?,
        ): Boolean = false

        override fun onConsoleMessage(consoleMessage: ConsoleMessage): Boolean = true

        override fun onGeolocationPermissionsShowPrompt(origin: String, callback: GeolocationPermissions.Callback) {
            callback.invoke(origin, false, false)
        }

        override fun onPermissionRequest(request: PermissionRequest) {
            val origin = request.origin
            val exactOrigin = origin != null && origin.scheme == "https" &&
                origin.host.equals(host, ignoreCase = true) && (origin.port == -1 || origin.port == 443)
            val live = this@EditorWebView.url?.let { current ->
                val parsed = Uri.parse(current)
                parsed.scheme == "https" && parsed.host.equals(host, ignoreCase = true)
            } == true
            if (preview || services == null || !exactOrigin || !live) {
                request.deny()
                return
            }
            val app = context.applicationContext as? BasaApplication
            val workspace = app?.workspace
            val busy = workspace?.meetings?.let { it.starting || it.isRecording } == true
            val granted = request.resources.filter { resource ->
                when (resource) {
                    PermissionRequest.RESOURCE_VIDEO_CAPTURE ->
                        ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
                    PermissionRequest.RESOURCE_AUDIO_CAPTURE ->
                        !busy && ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) ==
                            PackageManager.PERMISSION_GRANTED
                    else -> false
                }
            }
            if (granted.isEmpty()) request.deny() else request.grant(granted.toTypedArray())
        }
    }

    private companion object {
        /**
         * Gives the editor the `window.webkit.messageHandlers.basa` it posts to, answering with a promise, and hands it the
         * app's messages once it has started. Both directions share the `basaHost` channel. File inputs are captured here
         * because Android's native chooser callback has no trustworthy initiating frame.
         */
        const val SHIM = """(function () {
  if (window !== window.top || !window.basaHost) return;
  var ORIGIN = '__ORIGIN__';
  var LOAD_ERROR = __LOAD_ERROR__;
  var PREVIEW = __PREVIEW__;
  var host = window.basaHost, pending = new Map(), seq = 0, started = false;
  __RESOURCE_BASES__
  if (PREVIEW) {
    var memory = new Map();
    var storage = {
      get length() { return memory.size; },
      clear: function () { memory.clear(); },
      getItem: function (key) { var k = String(key); return memory.has(k) ? memory.get(k) : null; },
      key: function (index) { var keys = Array.from(memory.keys()); return index >= 0 && index < keys.length ? keys[index] : null; },
      removeItem: function (key) { memory.delete(String(key)); },
      setItem: function (key, value) { memory.set(String(key), String(value)); }
    };
    try { Object.defineProperty(window, 'localStorage', { value: storage, configurable: false }); } catch (_) {}
  }
  function post(message) { try { host.postMessage(JSON.stringify(message)); } catch (_) {} }
  function text(error) { return String((error && error.message) || error || 'Unknown error'); }
  function answer(id, value, error) {
    var message = { kind: 'answer', id: id, value: value === undefined ? null : value };
    if (error) message.error = error;
    post(message);
  }
  function failImport(importId) {
    if (!importId) return;
    try {
      var settled = basa.postMessage({ type: 'importDone', importId: importId, outcome: 'failed' });
      if (settled && settled.catch) settled.catch(function () {});
    } catch (_) {}
  }
  host.onmessage = function (event) {
    var message;
    try { message = JSON.parse(event.data); } catch (_) { return; }
    if (!message || typeof message !== 'object') return;
    if (message.kind === 'answer') {
      var waiting = pending.get(message.id);
      pending.delete(message.id);
      if (!waiting) return;
      if (message.error) waiting.reject(new Error(message.error)); else waiting.resolve(message.value);
      return;
    }
    if (typeof message.id !== 'number') return;
    if (!window.basa || typeof window.basa.receive !== 'function') {
      answer(message.id, null, 'The editor is not ready.');
      return;
    }
    Promise.resolve().then(function () { return window.basa.receive(message.body); }).then(
      function (value) { answer(message.id, value === undefined ? null : value); },
      function (error) { answer(message.id, null, text(error)); });
  };
  function send(body) {
    return new Promise(function (resolve, reject) {
      var id = ++seq;
      pending.set(id, { resolve: resolve, reject: reject });
      post({ kind: 'message', id: id, body: body });
    });
  }
  /* File bytes do not cross the bridge as one string: the app answers with an address on the files origin, which this
     page reads itself, and receives uploads in pieces. The editor's messages keep their shape. */
  var PIECE = 524288; /* base64 characters; a multiple of four, so every piece decodes on its own */
  var handed = null;  /* the file getFile answered last, so that saving it can name it instead of sending it back */
  function base64(buffer) {
    var bytes = new Uint8Array(buffer), parts = [];
    for (var i = 0; i < bytes.length; i += 24576) parts.push(btoa(String.fromCharCode.apply(null, bytes.subarray(i, i + 24576))));
    return parts.join('');
  }
  function read(url) {
    return fetch(url, { method: 'GET', credentials: 'omit' }).then(function (response) {
      if (!response.ok) throw new Error('read failed');
      return response.arrayBuffer();
    }).then(base64);
  }
  function getFile(body) {
    return send(body).then(function (reply) {
      if (!reply || !reply.url) return reply;
      return read(reply.url).then(function (data) {
        var file = { fileId: body.fileId, data: data };
        handed = file;
        setTimeout(function () { if (handed === file) handed = null; }, 0);
        return { meta: reply.meta, data: data };
      }, function () { return null; });
    });
  }
  function fetchImage(body) {
    return send(body).then(function (reply) {
      if (!reply || !reply.url) return reply;
      return read(reply.url).then(function (data) { return { type: reply.type, data: data }; }, function () { return null; });
    });
  }
  function stage(data, stages) {
    var at = 0, id = null;
    function next() {
      var piece = { type: 'stageFile', data: data.slice(at, at + PIECE) };
      if (id !== null) piece.stage = id;
      return send(piece).then(function (reply) {
        if (id === null) { id = reply.stage; stages.push(id); }
        at += PIECE;
        return at < data.length ? next() : id;
      });
    }
    return next();
  }
  function storeFiles(body) {
    var stages = [], files = [];
    var staged = body.files.reduce(function (previous, file) {
      return previous.then(function () { return stage(file.data, stages); }).then(function (id) {
        files.push({ name: file.name, type: file.type, stage: id });
      });
    }, Promise.resolve());
    return staged.then(function () { return send({ type: 'storeFiles', files: files }); }).catch(function (error) {
      stages.forEach(failImport);
      throw error;
    });
  }
  var basa = { postMessage: function (body) {
    if (body.type === 'getFile') return getFile(body);
    if (body.type === 'fetchImage') return fetchImage(body);
    if (body.type === 'storeFiles') return storeFiles(body);
    if (body.type === 'saveFile' && handed && body.data === handed.data) {
      var fileId = handed.fileId;
      handed = null;
      return send({ type: 'saveFile', name: body.name, mimeType: body.mimeType, fileId: fileId });
    }
    return send(body);
  } };
  Object.defineProperty(window, 'webkit', { value: { messageHandlers: { basa: basa } }, configurable: false });
  function start() {
    if (started) return;
    started = true;
    Promise.resolve(window.basaStartup).then(function () {
      if (window.basa) { post({ kind: 'started' }); return; }
      var root = document.getElementById('root');
      post({ kind: 'started', error: (root && root.textContent) || LOAD_ERROR });
    }, function (error) { post({ kind: 'started', error: text(error) }); });
  }
  function wait() {
    if (started) return;
    if (window.basa || window.basaStartup) { start(); return; }
    var timer = setTimeout(start, 8000);
    window.addEventListener('basa-started', function () { clearTimeout(timer); start(); }, { once: true });
  }
  if (document.readyState === 'complete') wait(); else window.addEventListener('load', wait, { once: true });
  document.addEventListener('click', function (event) {
    var target = event.target;
    if (!target || !target.closest) return;
    var input = target.closest('input[type="file"]');
    if (!input) return;
    event.preventDefault();
    event.stopPropagation();
    var accept = input.accept || '';
    var multiple = input.multiple === true;
    var capture = input.getAttribute('capture');
    basa.postMessage({ type: 'pickFiles', accept: accept, multiple: multiple, capture: capture === null ? false : capture }).then(function (picked) {
      var list = Array.isArray(picked) ? picked : [];
      if (!list.length) { input.dispatchEvent(new Event('cancel', { bubbles: true })); return; }
      var importId = list[0].importId || '';
      Promise.all(list.map(function (entry) {
        return fetch(entry.url, { method: 'GET', credentials: 'omit' }).then(function (response) {
          if (!response.ok) throw new Error('pick failed');
          return response.blob();
        }).then(function (blob) {
          return new File([blob], entry.name || 'file', { type: entry.type || blob.type || '' });
        });
      })).then(function (files) {
        var transfer = new DataTransfer();
        files.forEach(function (file) { transfer.items.add(file); });
        if (importId) input.dataset.basaImportId = importId;
        input.files = transfer.files;
        input.dispatchEvent(new Event('change', { bubbles: true }));
      }, function () {
        failImport(importId);
        input.dispatchEvent(new Event('cancel', { bubbles: true }));
      });
    }, function () { input.dispatchEvent(new Event('cancel', { bubbles: true })); });
  }, true);
})();"""
    }
}

/** A JSON object the Rust core returned as text. */
fun editorObject(json: String): JSONObject = JSONTokener(json).nextValue() as JSONObject
