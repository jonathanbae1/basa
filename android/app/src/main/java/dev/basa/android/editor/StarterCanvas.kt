package dev.basa.android.editor

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import dev.basa.android.R
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalReduceMotion
import org.json.JSONArray
import org.json.JSONObject

/** A read-only starter preview on its own origin with no vault, file services, storage or network. */
@Composable
fun StarterCanvas(
    mirrorJson: String,
    loads: Map<String, String>,
    selected: String,
    onSelect: (String) -> Unit,
    onRendered: (String) -> Unit,
    onFailure: (String) -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val selectedState = rememberUpdatedState(selected)
    val loadsState = rememberUpdatedState(loads)
    val mirrorState = rememberUpdatedState(mirrorJson)
    val selectState = rememberUpdatedState(onSelect)
    val renderedState = rememberUpdatedState(onRendered)
    val failureState = rememberUpdatedState(onFailure)
    val reduceState = rememberUpdatedState(LocalReduceMotion.current)
    val holder = androidx.compose.runtime.remember { StarterCanvasHolder() }
    DisposableEffect(holder) {
        onDispose { holder.detach() }
    }
    AndroidView(
        modifier = Modifier.fillMaxSize().background(colors.canvas),
        factory = { viewContext ->
            val malformed = viewContext.getString(R.string.foundation_editor_malformed)
            val readOnly = viewContext.getString(R.string.foundation_editor_refused)
            val stopped = viewContext.getString(R.string.foundation_editor_stopped)
            val listener = object : EditorWebView.Listener {
                override fun started(error: String?) {
                    if (error != null) {
                        failureState.value(error)
                        return
                    }
                    holder.started = true
                    val pages = try {
                        JSONArray(mirrorState.value)
                    } catch (_: Exception) {
                        failureState.value(malformed)
                        return
                    }
                    holder.send(JSONObject().put("type", "mirror").put("pages", pages))
                    holder.show(selectedState.value, loadsState.value, failureState.value, malformed)
                }

                override fun received(message: JSONObject, reply: (Any?, String?) -> Unit) {
                    when (message.opt("type") as? String) {
                        "pageRendered" -> {
                            val id = message.opt("pageId") as? String
                            if (id != null && id == holder.loadedId && id == selectedState.value) {
                                renderedState.value(id)
                            }
                            reply(null, null)
                        }
                        "openPage" -> {
                            val id = message.opt("pageId") as? String
                            if (id != null && loadsState.value.containsKey(id)) selectState.value(id)
                            reply(null, null)
                        }
                        "log" -> {
                            if (message.opt("level") == "error") {
                                val text = message.opt("text") as? String
                                if (text != null && text.startsWith("host message failed:")) failureState.value(text)
                            }
                            reply(null, null)
                        }
                        "preferences" -> {
                            if (message.opt("operation") == "get") {
                                reply(
                                    JSONObject()
                                        .put("readingMode", true)
                                        .put("reduceMotion", reduceState.value)
                                        .put("canOpenPageInNewTab", false),
                                    null,
                                )
                            } else {
                                reply(null, null)
                            }
                        }
                        "propertyTypes" -> {
                            if (message.opt("operation") == "read") {
                                reply(JSONObject(), null)
                            } else {
                                reply(null, readOnly)
                            }
                        }
                        "backlinks", "unlinkedMentions" -> reply(JSONObject().put("items", JSONArray()), null)
                        "pageHtml" -> reply(JSONObject().put("html", JSONObject.NULL), null)
                        "pickFiles" -> reply(JSONArray(), null)
                        "toast" -> reply(JSONObject().put("action", false), null)
                        "dialog" -> reply(null, null)
                        "getFile", "fetchImage", "fetchLinkPreview" -> reply(null, null)
                        "fileExists", "openHtmlFile", "openVaultLink", "copyImage" -> reply(false, null)
                        "embedContent", "embedFolder" -> reply(JSONObject().put("ok", false), null)
                        "write", "execute", "storeFiles", "saveFile", "embedFrame" -> reply(null, readOnly)
                        else -> reply(null, null)
                    }
                }

                override fun answered(id: Int, value: Any?, error: String?) = Unit

                override fun processLost() {
                    holder.started = false
                    holder.loadedId = null
                    failureState.value(stopped)
                }
            }
            EditorWebView(viewContext, listener, services = null, preview = true).also { holder.attach(it) }
        },
        update = {
            if (holder.started) {
                val malformed = context.getString(R.string.foundation_editor_malformed)
                holder.show(selectedState.value, loadsState.value, failureState.value, malformed)
            }
        },
        onRelease = { view ->
            holder.detach()
            view.destroy()
        },
    )
}

private class StarterCanvasHolder {
    private var webView: EditorWebView? = null
    private var nextId = 0
    var started = false
    var loadedId: String? = null

    fun attach(view: EditorWebView) {
        webView = view
        started = false
        loadedId = null
    }

    fun detach() {
        webView = null
        started = false
        loadedId = null
    }

    fun send(message: JSONObject) {
        val target = webView ?: return
        target.send(++nextId, message)
    }

    fun show(
        selected: String,
        loads: Map<String, String>,
        onFailure: (String) -> Unit,
        malformed: String,
    ) {
        if (!started || loadedId == selected) return
        val raw = loads[selected] ?: return
        val load = try {
            editorObject(raw)
        } catch (_: Exception) {
            onFailure(malformed)
            return
        }
        try {
            load.put("readOnly", true)
            load.put("restore", JSONObject().put("scrollTop", 0.0))
        } catch (_: Exception) {
            onFailure(malformed)
            return
        }
        loadedId = selected
        send(load)
    }
}
