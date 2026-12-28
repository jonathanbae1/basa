package dev.basa.android

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.IOException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import java.util.concurrent.Executors
import kotlinx.coroutines.CancellationException
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.PageSession
import uniffi.basa_ffi.VaultHandle

class EditorException(message: String) : IOException(message)

/**
 * The app's side of the editor bridge for one page at a time. Edits, commands and page changes run in the order they arrive;
 * the Rust core runs on a thread of its own.
 */
class EditorHost(context: Context, private val scope: CoroutineScope, private val vault: VaultHandle) : EditorWebView.Listener {
    var failure by mutableStateOf<String?>(null)
        private set
    var openPage by mutableStateOf<String?>(null)
        private set

    private val core = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
    private val preferences = context.getSharedPreferences("editor", Context.MODE_PRIVATE)
    private val queue = Channel<suspend () -> Unit>(Channel.UNLIMITED)
    private val answers = HashMap<Int, CompletableDeferred<Any?>>()
    private val started = CompletableDeferred<Unit>()
    private var nextId = 0
    private var session: PageSession? = null
    private var needsReload = false

    // Work queued or running. A flush is complete only when none is left behind it.
    private var outstanding = 0
    private var serial = 0L

    val view = EditorWebView(context, this)

    init {
        scope.launch {
            for (work in queue) {
                try {
                    work()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    failure = error.message ?: error.toString()
                } finally {
                    outstanding--
                }
            }
        }
    }

    private fun enqueue(work: suspend () -> Unit) {
        outstanding++
        serial++
        queue.trySend(work)
    }

    fun open(id: String) {
        scope.launch {
            try {
                started.await()
                if (openPage != null) flush()
            } catch (error: EditorException) {
                failure = error.message
                return@launch
            }
            enqueue {
                val (next, load, mirror) = withContext(core) {
                    val next = vault.openPage(id)
                    Triple(next, editorObject(next.load()), vault.mirrorJson())
                }
                send(JSONObject().put("type", "mirror").put("pages", JSONArray(mirror)))
                send(load)
                session = next
                openPage = id
                needsReload = false
                failure = null
            }
        }
    }

    /**
     * Returns when everything typed is on disk. A flush can post a title change and a body edit; their answers can reveal
     * more edits, so it asks again until the editor is clean and nothing is queued.
     */
    suspend fun flush() {
        val page = openPage ?: return
        repeat(20) {
            val before = serial
            val reply = send(JSONObject().put("type", "flush").put("pageId", page), 5_000) as? JSONObject
                ?: throw EditorException("Couldn’t confirm that your edits were saved.")
            val settled = CompletableDeferred<Unit>()
            if (outstanding > 0) {
                enqueue { settled.complete(Unit) }
                settled.await()
            }
            if (!reply.getBoolean("dirty") && serial == before) return
        }
        throw EditorException("Edits are still pending. Finish typing and try again.")
    }

    /** The app is going to the background: save what is typed, and say so on the page if that fails. */
    fun leave() {
        scope.launch {
            try {
                flush()
            } catch (error: EditorException) {
                failure = error.message
            }
        }
    }

    private suspend fun send(message: JSONObject, timeoutMs: Long = 30_000): Any? {
        val id = ++nextId
        val answer = CompletableDeferred<Any?>()
        answers[id] = answer
        view.send(id, message)
        try {
            return withTimeout(timeoutMs) { answer.await() }
        } catch (_: kotlinx.coroutines.TimeoutCancellationException) {
            throw EditorException("The editor didn’t respond. Your page is still open.")
        } finally {
            answers.remove(id)
        }
    }

    override fun started(error: String?) {
        if (error == null) {
            started.complete(Unit)
        } else {
            failure = error
            started.completeExceptionally(EditorException(error))
        }
    }

    override fun answered(id: Int, value: Any?, error: String?) {
        val answer = answers[id] ?: return
        if (error == null) answer.complete(value) else answer.completeExceptionally(EditorException(error))
    }

    override fun processLost() {
        failure = "The editor stopped. Reopen Basa to check the page’s last saved version."
        answers.values.toList().forEach { it.completeExceptionally(EditorException(failure!!)) }
    }

    override fun received(message: JSONObject, reply: (Any?, String?) -> Unit) {
        when (val type = message.getString("type")) {
            "write" -> enqueue { write(message) }
            "execute" -> enqueue { execute(message) }
            "resync" -> enqueue { reconcile() }
            "log" -> {
                val text = message.optString("text")
                android.util.Log.println(if (message.optString("level") == "error") android.util.Log.ERROR else android.util.Log.INFO, "BasaEditor", text)
                if (message.optString("level") == "error" && text.startsWith("host message failed:")) failure = text
            }
            "preferences" -> return reply(preferences(message), null)
            "propertyTypes" -> return reply(JSONObject(), null)
            "backlinks", "unlinkedMentions" -> return reply(JSONObject().put("items", JSONArray()), null)
            "ready", "pageRendered", "titleDraft", "metrics", "state", "formatState", "scroll", "blockDrag", "pageDrag" -> {}
            else -> {
                android.util.Log.w("BasaEditor", "not handled yet: $type")
                return reply(null, "Not available on Android yet: $type")
            }
        }
        reply(null, null)
    }

    private fun preferences(message: JSONObject): JSONObject {
        val values = JSONObject(preferences.getString("values", "{}")!!)
        val patch = message.optJSONObject("patch")
        if (message.optString("operation") == "set" && patch != null) {
            for (key in patch.keys()) values.put(key, patch.get(key))
            preferences.edit().putString("values", values.toString()).apply()
        }
        return values
    }

    private suspend fun write(message: JSONObject) {
        val session = session
        if (session == null || message.getString("pageId") != openPage) throw EditorException("The page changed before this edit was saved.")
        val replies = withContext(core) { session.write(message.toString()).map(::editorObject) }
        val ack = replies.firstOrNull() ?: throw EditorException("The workspace didn’t acknowledge the edit.")
        failure = when (ack.optString("outcome")) {
            "applied", "merged" -> null
            "conflict" -> "This page changed somewhere else at the same time. Both versions were kept."
            else -> ack.optString("error").ifEmpty { "Couldn’t save the page." }
        }
        send(ack)
        for (reply in replies.drop(1)) accept(reply, session)
        if (needsReload) reloadWhenClean(session)
    }

    private suspend fun execute(message: JSONObject) {
        val (result, mirror) = withContext(core) { editorObject(vault.execute(message.toString())) to vault.mirrorJson() }
        if (!result.optBoolean("ok")) failure = result.optString("error").ifEmpty { "The change was refused." }
        send(result)
        send(JSONObject().put("type", "mirror").put("pages", JSONArray(mirror)))
        reconcile()
    }

    private suspend fun reconcile() {
        val session = session ?: return
        withContext(core) { session.externalChange() }?.let { accept(editorObject(it), session) }
        if (needsReload) reloadWhenClean(session)
    }

    private suspend fun accept(message: JSONObject, session: PageSession) {
        when (val type = message.getString("type")) {
            "patch" -> {
                val revision = message.getString("toRevision")
                var reply: JSONObject? = null
                try {
                    reply = send(message, 5_000) as? JSONObject
                } catch (error: EditorException) {
                    needsReload = true
                    throw error
                } finally {
                    val applied = reply?.optBoolean("applied") == true
                    withContext(core) { session.patchResult(revision, applied) }
                }
                if (reply?.optBoolean("applied") != true && (reply?.optString("reason", "stale") ?: "stale") == "stale") needsReload = true
            }
            "reload" -> needsReload = true
            "conflictCopies" -> {}
            else -> throw EditorException("Unknown reply from the workspace: $type")
        }
    }

    private suspend fun reloadWhenClean(session: PageSession) {
        val page = openPage ?: return
        val reply = send(JSONObject().put("type", "flush").put("pageId", page), 5_000) as? JSONObject
        if (reply?.optBoolean("dirty", true) != false) return
        send(withContext(core) { editorObject(session.load()) })
        needsReload = false
    }
}
