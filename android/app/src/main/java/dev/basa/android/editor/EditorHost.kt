package dev.basa.android.editor

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.print.PrintAttributes
import android.print.PrintManager
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.R
import dev.basa.android.app.EditorPort
import dev.basa.android.app.Workspace
import dev.basa.android.app.applyCommands
import dev.basa.android.app.copyJsonObject
import dev.basa.android.shell.Route
import dev.basa.android.shell.Sheet
import dev.basa.android.shell.TaskTarget
import dev.basa.android.shell.Visit
import dev.basa.android.ui.ScrollChrome
import java.io.IOException
import java.util.Locale
import java.util.TimeZone
import kotlin.coroutines.resume
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.basa_ffi.FfiChangeEvent
import uniffi.basa_ffi.PageSession

class EditorException(message: String) : IOException(message)

private fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    else -> (this as? ContextWrapper)?.baseContext?.findActivity()
}

/**
 * The app's side of the editor bridge for one page visit. Edits, commands and page changes run in the order they arrive;
 * the Rust core runs on a thread of its own.
 */
class EditorHost(
    private val workspace: Workspace,
    visit: Visit,
    private val services: EditorServices,
) : EditorPort, EditorMetrics, EditorWebView.Listener {
    override val visitId: String = visit.id
    override val pageId: String = (visit.route as Route.Page).pageId
    override val scroll = ScrollChrome()

    internal var failure by mutableStateOf<String?>(null)
        private set
    internal var openPageId by mutableStateOf<String?>(null)
        private set

    private var view: EditorWebView? = null
    private var released = false
    private var mounted = false
    private var startReady = false
    private var workerJob: Job? = null
    private val queue = Channel<suspend () -> Unit>(Channel.UNLIMITED)
    private val answers = HashMap<Int, CompletableDeferred<Any?>>()
    private var nextId = 0
    @Volatile private var session: PageSession? = null
    private var openPage: String? = null
    private var needsReload = false
    private var outstanding = 0
    private var serial = 0L
    private var draftTimestamp: Long? = null
    private var conflictCopy: String? = null
    private var lastScrollTop = 0f

    init {
        workerJob = workspace.scope.launch {
            for (work in queue) {
                try {
                    work()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    fail(error)
                } finally {
                    outstanding--
                }
            }
        }
    }

    private fun appString(id: Int, vararg args: Any): String =
        if (args.isEmpty()) workspace.application.getString(id) else workspace.application.getString(id, *args)

    private fun fail(error: Throwable) {
        if (error is CancellationException) throw error
        failure = workspace.message(error)
    }

    private fun enqueue(work: suspend () -> Unit) {
        if (released) return
        outstanding++
        serial++
        queue.trySend(work)
    }

    fun mount(view: EditorWebView) {
        if (released) return
        this.view = view
        mounted = true
        openWhenReady()
    }

    private fun openWhenReady() {
        if (released || !mounted || openPage != null || !startReady) return
        workspace.scope.launch {
            try {
                if (openPage != null) flush()
                enqueue { openCurrentPage() }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                fail(error)
            }
        }
    }

    private suspend fun openCurrentPage() {
        val (load, mirror, kept) = workspace.perform { vault ->
            val next = vault.openPage(pageId)
            val loaded = editorObject(next.load())
            val mirrored = vault.mirrorJson()
            val keptAside = next.keptAside()
            session = next
            Triple(loaded, mirrored, keptAside)
        }
        send(JSONObject().put("type", "mirror").put("pages", JSONArray(mirror)))
        send(load)
        openPage = pageId
        openPageId = pageId
        needsReload = false
        failure = null
        draftTimestamp = kept
        val target = workspace.navigator.revealTask
        if (target != null && target.pageId == pageId) {
            val answer = send(
                JSONObject().put("type", "revealTask").put("pageId", pageId).put("index", target.index.toInt()),
                5_000L,
            )
            if (answer == true) workspace.navigator.consumeTask(target)
        }
    }

    override suspend fun flush() {
        val page = openPage ?: return
        if (services.pendingImports > 0) {
            throw EditorException(appString(R.string.foundation_editor_pending))
        }
        repeat(20) {
            val before = serial
            val reply = send(JSONObject().put("type", "flush").put("pageId", page), 5_000L) as? JSONObject
                ?: throw EditorException(appString(R.string.foundation_save_confirm))
            val dirty = reply.opt("dirty") as? Boolean
                ?: throw EditorException(appString(R.string.foundation_editor_malformed))
            val settled = CompletableDeferred<Unit>()
            if (outstanding > 0) {
                enqueue { settled.complete(Unit) }
                settled.await()
            }
            if (!dirty && serial == before) {
                reply.optJSONObject("view")?.let { viewState ->
                    val top = viewState.optDouble("scrollTop", 0.0)
                    if (top.isFinite()) {
                        lastScrollTop = top.toFloat().coerceAtLeast(0f)
                        workspace.navigator.updateView(visitId, lastScrollTop)
                    }
                }
                failure?.let { throw EditorException(it) }
                return
            }
        }
        throw EditorException(appString(R.string.foundation_editor_pending))
    }

    override suspend fun selectedText(): String? {
        val target = view ?: return null
        if (openPage == null || failure != null) return null
        val raw = withContext(Dispatchers.Main.immediate) {
            suspendCancellableCoroutine<String?> { continuation ->
                target.evaluateJavascript("String(window.getSelection() ?? '')") { result ->
                    if (continuation.isActive) continuation.resume(result)
                }
            }
        }
        val text = try {
            JSONTokener(raw ?: return null).nextValue() as? String
        } catch (_: Exception) {
            null
        }
        return text?.takeIf { it.isNotBlank() }
    }

    override suspend fun insertMarkdown(markdown: String): Boolean {
        if (openPage != pageId) return false
        val reply = send(
            JSONObject().put("type", "insertMarkdown").put("pageId", pageId).put("markdown", markdown),
            5_000L,
        )
        return reply == true
    }

    override suspend fun fill(fields: JSONObject) {
        val command = copyJsonObject(fields)
        command.put("type", "page.applyTemplate")
        command.put("id", pageId)
        val now = System.currentTimeMillis()
        command.put("now", now)
        command.put("tzOffsetMinutes", TimeZone.getDefault().getOffset(now) / 60_000)
        val (load, mirror) = workspace.perform { vault ->
            vault.applyCommands(listOf(command))
            val active = session ?: vault.openPage(pageId).also { session = it }
            editorObject(active.load()) to vault.mirrorJson()
        }
        send(JSONObject().put("type", "mirror").put("pages", JSONArray(mirror)))
        val withFocus = copyJsonObject(load).put("focus", "start")
        send(withFocus)
        openPage = pageId
        openPageId = pageId
        needsReload = false
        failure = null
        workspace.refresh()
    }

    override suspend fun print(title: String) {
        val target = view ?: throw EditorException(appString(R.string.foundation_editor_not_mounted))
        val activity = target.context.findActivity() ?: throw EditorException(appString(R.string.foundation_editor_not_ready))
        val manager = activity.getSystemService(Context.PRINT_SERVICE) as? PrintManager
            ?: throw EditorException(appString(R.string.foundation_print_failed))
        val sanitized = title
            .map { if (it == '/' || it == '\\' || it == ':' || it == '\n' || it == '\r' || it == '\u0000') '-' else it }
            .joinToString("")
            .trim()
            .ifEmpty { appString(R.string.foundation_print_job) }
            .take(80)
        val country = Locale.getDefault().country
        val paper = if (country == "US" || country == "CA" || country == "MX") {
            PrintAttributes.MediaSize.NA_LETTER
        } else {
            PrintAttributes.MediaSize.ISO_A4
        }
        val attributes = PrintAttributes.Builder().setMediaSize(paper).build()
        withContext(Dispatchers.Main.immediate) {
            val adapter = target.createPrintDocumentAdapter(sanitized)
            manager.print(sanitized, adapter, attributes)
        }
    }

    override fun scrollToTop() {
        if (openPage == null) return
        workspace.scope.launch {
            try {
                send(JSONObject().put("type", "scrollToTop").put("pageId", pageId), 5_000L)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    override fun revealTask(index: UInt) {
        if (openPage == null) return
        workspace.scope.launch {
            try {
                val reply = send(
                    JSONObject().put("type", "revealTask").put("pageId", pageId).put("index", index.toInt()),
                    5_000L,
                )
                if (reply == true) workspace.navigator.consumeTask(TaskTarget(pageId, index))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    override fun changed(event: FfiChangeEvent) {
        if (released || openPage != pageId) return
        if (event.changed.contains(pageId) || event.removed.contains(pageId)) {
            enqueue { reconcileSession() }
        }
    }

    override fun reconcile() {
        if (released || openPage == null) return
        enqueue { reconcileSession() }
    }

    override fun updateAppearance() {
        val target = view ?: return
        workspace.scope.launch {
            try {
                val values = workspace.editorPreferences()
                val zoom = (workspace.application.resources.configuration.fontScale * 100f).roundToInt()
                withContext(Dispatchers.Main.immediate) {
                    target.settings.textZoom = zoom.coerceAtLeast(50)
                }
                if (openPage != null) {
                    send(JSONObject().put("type", "preferencesChanged").put("values", values))
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    override fun release() {
        if (released) return
        released = true
        workerJob?.cancel()
        workerJob = null
        val pending = answers.values.toList()
        answers.clear()
        val error = EditorException(appString(R.string.foundation_editor_stopped))
        for (answer in pending) answer.completeExceptionally(error)
        view = null
        mounted = false
        startReady = false
        workspace.detachEditor(this)
        val closing = session
        session = null
        workspace.application.processScope.launch {
            try {
                withContext(Dispatchers.IO) { closing?.close() }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                android.util.Log.e("Basa", "Closing the page session failed", error)
            }
        }
    }

    fun retry() {
        if (released) return
        failure = null
        if (!startReady) {
            view?.reload()
            return
        }
        if (openPage == null) {
            openWhenReady()
        } else {
            workspace.scope.launch {
                try {
                    flush()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    fail(error)
                }
            }
        }
    }

    fun retrySave() {
        workspace.scope.launch {
            try {
                flush()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                fail(error)
            }
        }
    }

    fun recover(restore: Boolean) {
        val draft = draftTimestamp ?: return
        enqueue {
            val active = session ?: return@enqueue
            try {
                if (restore) {
                    val (load, mirror) = workspace.perform { vault ->
                        editorObject(active.restoreKeptAside()) to vault.mirrorJson()
                    }
                    send(JSONObject().put("type", "mirror").put("pages", JSONArray(mirror)))
                    send(load)
                    workspace.refresh()
                } else {
                    workspace.perform { active.discardKeptAside() }
                }
                draftTimestamp = null
                failure = null
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    fun discardEdits() {
        enqueue {
            val active = session ?: throw EditorException(appString(R.string.foundation_editor_not_mounted))
            try {
                val load = workspace.perform {
                    active.discardKeptAside()
                    editorObject(active.load())
                }
                send(load)
                failure = null
                draftTimestamp = null
                workspace.refresh()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    fun resolve(keepMine: Boolean) {
        val copy = conflictCopy ?: return
        enqueue {
            val active = session ?: throw EditorException(appString(R.string.foundation_editor_not_mounted))
            try {
                val load = workspace.perform {
                    editorObject(if (keepMine) active.keepMine(copy) else active.load())
                }
                send(load)
                conflictCopy = null
                failure = null
                workspace.refresh()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    override suspend fun getMetrics(): JSONObject = error("Unavailable")

    override fun started(error: String?) {
        if (released) return
        if (error == null) {
            startReady = true
            openWhenReady()
        } else {
            fail(EditorException(error))
        }
    }

    override fun answered(id: Int, value: Any?, error: String?) {
        val answer = answers.remove(id) ?: return
        if (error == null) answer.complete(value) else answer.completeExceptionally(EditorException(error))
    }

    override fun processLost() {
        if (released) return
        val error = EditorException(appString(R.string.foundation_editor_stopped))
        fail(error)
        startReady = false
        val pending = answers.values.toList()
        answers.clear()
        for (answer in pending) answer.completeExceptionally(error)
    }

    override fun received(message: JSONObject, reply: (Any?, String?) -> Unit) {
        if (released) {
            reply(null, appString(R.string.foundation_editor_unavailable))
            return
        }
        val type = message.optString("type")
        when (type) {
            "write" -> {
                enqueue { write(message) }
                reply(null, null)
            }
            "execute" -> {
                enqueue { execute(message) }
                reply(null, null)
            }
            "resync" -> {
                enqueue { reconcileSession() }
                reply(null, null)
            }
            "scroll" -> {
                handleScroll(message)
                reply(null, null)
            }
            "state" -> {
                handleState(message)
                reply(null, null)
            }
            "log" -> {
                val text = message.optString("text")
                android.util.Log.println(
                    if (message.optString("level") == "error") android.util.Log.ERROR else android.util.Log.INFO,
                    "BasaEditor",
                    text,
                )
                if (message.optString("level") == "error" && text.startsWith("host message failed:")) failure = text
                reply(null, null)
            }
            "openPage" -> {
                message.optString("pageId").takeIf { it.isNotEmpty() }?.let { workspace.navigator.open(it) }
                reply(null, null)
            }
            "openTag" -> {
                val tag = message.optString("tag")
                if (tag.isNotEmpty()) workspace.navigator.go(Route.Tag(tag))
                reply(null, null)
            }
            "openToday" -> {
                val date = message.optString("date")
                if (date.isNotEmpty()) workspace.dailyNote(date)
                reply(null, null)
            }
            "openRunDiffs" -> {
                val agent = message.optString("agent")
                val start = message.optDouble("start", Double.NaN)
                val finish = message.optDouble("finish", Double.NaN)
                if (agent.isNotEmpty() && start.isFinite() && finish.isFinite()) {
                    val route = dev.basa.android.inbox.runRoute(agent, start, finish)
                    if (route != null) workspace.navigator.go(Route.Run(route))
                }
                reply(null, null)
            }
            "openLink" -> {
                val href = message.optString("href")
                if (!FileExchange.openLink(workspace.application, href)) {
                    workspace.notice(appString(R.string.foundation_open_link_failed))
                }
                reply(null, null)
            }
            "askAgent" -> {
                val id = message.optString("pageId")
                val prompt = message.opt("prompt") as? String
                if (id == pageId && prompt != null) {
                    workspace.askAssistant(id, prompt, message.optJSONObject("context") ?: JSONObject())
                }
                reply(null, null)
            }
            "browseTemplates" -> {
                val id = message.optString("pageId")
                if (id == pageId) workspace.navigator.show(Sheet.Fill(id))
                reply(null, null)
            }
            "embedFrame" -> {
                services.positionPlayer(message)
                reply(null, null)
            }
            "preferences" -> launchReply(reply) {
                if (message.optString("operation") == "set") {
                    val patch = message.optJSONObject("patch")
                        ?: throw EditorException(appString(R.string.foundation_editor_malformed))
                    workspace.setEditorPreferences(patch)
                    JSONObject.NULL
                } else {
                    workspace.editorPreferences()
                }
            }
            "propertyTypes" -> launchReply(reply) {
                if (message.optString("operation") == "write") {
                    val objectValue = message.optJSONObject("types")
                        ?: throw EditorException(appString(R.string.foundation_editor_malformed))
                    val map = mutableMapOf<String, String>()
                    val keys = objectValue.keys()
                    while (keys.hasNext()) {
                        val key = keys.next()
                        val value = objectValue.opt(key)
                        if (value !is String) throw EditorException(appString(R.string.foundation_editor_malformed))
                        map[key] = value
                    }
                    workspace.writePropertyTypes(map)
                    JSONObject.NULL
                } else {
                    val result = JSONObject()
                    for ((key, value) in workspace.propertyTypes()) result.put(key, value)
                    result
                }
            }
            "pageHtml" -> launchReply(reply) {
                val id = message.optString("pageId", pageId)
                val anchor = message.opt("anchor") as? String
                val html = workspace.perform { it.embedHtml(id, anchor) }
                JSONObject().put("html", html ?: JSONObject.NULL)
            }
            "backlinks" -> launchReply(reply) {
                val id = message.optString("pageId", pageId)
                val links = workspace.perform { it.backlinks(id) }
                val items = JSONArray()
                for (link in links) {
                    items.put(
                        JSONObject()
                            .put("pageId", link.sourceId)
                            .put("title", link.title)
                            .put("icon", link.icon ?: JSONObject.NULL)
                            .put("contexts", JSONArray(link.contexts)),
                    )
                }
                JSONObject().put("items", items)
            }
            "unlinkedMentions" -> launchReply(reply) {
                val id = message.optString("pageId", pageId)
                val mentions = workspace.perform { it.unlinkedMentions(id, 100u) }
                val items = JSONArray()
                for (mention in mentions) {
                    items.put(
                        JSONObject()
                            .put("pageId", mention.sourceId)
                            .put("title", mention.title)
                            .put("icon", mention.icon ?: JSONObject.NULL)
                            .put("snippet", mention.snippet)
                            .put("block", mention.block.toLong())
                            .put("from", mention.from.toLong())
                            .put("to", mention.to.toLong())
                            .put("text", mention.text),
                    )
                }
                JSONObject().put("items", items)
            }
            "applyStarter" -> {
                workspace.scope.launch {
                    try {
                        val starter = message.optString("starter")
                        if (starter.isEmpty()) throw EditorException(appString(R.string.foundation_editor_malformed))
                        val fields = dev.basa.android.library.starterFields(workspace.application, starter)
                        workspace.fillPage(pageId, fields)
                        reply(JSONObject().put("ok", true), null)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        reply(JSONObject().put("ok", false).put("error", workspace.message(error)), null)
                    }
                }
            }
            "ready", "pageRendered", "metrics", "titleDraft", "formatState", "blockDrag", "pageDrag" -> reply(null, null)
            else -> reply(null, appString(R.string.foundation_editor_unknown_message, type))
        }
    }

    private fun launchReply(reply: (Any?, String?) -> Unit, work: suspend () -> Any?) {
        workspace.scope.launch {
            try {
                val value = work()
                reply(value, null)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                reply(null, workspace.message(error))
            }
        }
    }

    private fun handleScroll(message: JSONObject) {
        if (message.optString("pageId") != pageId) return
        val top = message.optDouble("top", Double.NaN)
        if (!top.isFinite()) return
        lastScrollTop = top.toFloat().coerceAtLeast(0f)
        scroll.scrolled(lastScrollTop)
        workspace.navigator.updateView(visitId, lastScrollTop)
    }

    private fun handleState(message: JSONObject) {
        if (message.optString("pageId").let { it.isNotEmpty() && it != pageId }) return
        val from = message.optInt("selectionFrom", Int.MIN_VALUE)
        val to = message.optInt("selectionTo", Int.MIN_VALUE)
        if (from != Int.MIN_VALUE && to != Int.MIN_VALUE) {
            workspace.navigator.updateView(visitId, lastScrollTop, from to to)
        }
    }

    private suspend fun send(message: JSONObject, timeoutMs: Long = 30_000L): Any? {
        val target = view ?: throw EditorException(appString(R.string.foundation_editor_not_mounted))
        val id = withContext(Dispatchers.Main.immediate) { ++nextId }
        val answer = CompletableDeferred<Any?>()
        answers[id] = answer
        withContext(Dispatchers.Main.immediate) { target.send(id, message) }
        try {
            return withTimeout(timeoutMs) { answer.await() }
        } catch (_: TimeoutCancellationException) {
            throw EditorException(appString(R.string.foundation_editor_timeout))
        } finally {
            answers.remove(id)
        }
    }

    private suspend fun write(message: JSONObject) {
        val active = session
        if (active == null || message.optString("pageId") != openPage) {
            throw EditorException(appString(R.string.foundation_editor_page_changed))
        }
        val replies = workspace.perform { active.write(message.toString()).map(::editorObject) }
        val ack = replies.firstOrNull() ?: throw EditorException(appString(R.string.foundation_editor_no_ack))
        failure = when (ack.optString("outcome")) {
            "applied", "merged" -> null
            "conflict" -> appString(R.string.foundation_conflict_message)
            else -> ack.optString("error").ifEmpty { appString(R.string.foundation_editor_save_unknown) }
        }
        send(ack)
        for (reply in replies.drop(1)) accept(reply, active)
        if (needsReload) reloadWhenClean(active)
    }

    private suspend fun execute(message: JSONObject) {
        val (result, mirror) = workspace.perform { vault ->
            editorObject(vault.execute(message.toString())) to vault.mirrorJson()
        }
        if (!result.optBoolean("ok")) {
            failure = result.optString("error").ifEmpty { appString(R.string.foundation_editor_refused) }
        }
        send(result)
        send(JSONObject().put("type", "mirror").put("pages", JSONArray(mirror)))
        reconcileSession()
    }

    private suspend fun reconcileSession() {
        val active = session ?: return
        workspace.perform { active.externalChange() }?.let { accept(editorObject(it), active) }
        if (needsReload) reloadWhenClean(active)
    }

    private suspend fun accept(message: JSONObject, active: PageSession) {
        when (val type = message.optString("type")) {
            "patch" -> {
                val revision = message.optString("toRevision")
                var reply: JSONObject? = null
                try {
                    reply = send(message, 5_000L) as? JSONObject
                } catch (error: EditorException) {
                    needsReload = true
                    throw error
                } finally {
                    val applied = reply?.optBoolean("applied") == true
                    workspace.perform { active.patchResult(revision, applied) }
                }
                if (reply?.optBoolean("applied") != true && (reply?.optString("reason", "stale") ?: "stale") == "stale") {
                    needsReload = true
                }
            }
            "reload" -> needsReload = true
            "conflictCopies" -> conflictCopy = message.optJSONArray("copies")?.optString(0)?.takeIf { it.isNotEmpty() }
            else -> throw EditorException(appString(R.string.foundation_editor_malformed))
        }
    }

    private suspend fun reloadWhenClean(active: PageSession) {
        val page = openPage ?: return
        val reply = send(JSONObject().put("type", "flush").put("pageId", page), 5_000L) as? JSONObject
        if (reply?.optBoolean("dirty", true) != false) return
        send(workspace.perform { editorObject(active.load()) })
        needsReload = false
    }
}
