package dev.basa.android.editor

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintManager
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.BuildConfig
import dev.basa.android.R
import dev.basa.android.app.EditorPort
import dev.basa.android.app.Workspace
import dev.basa.android.app.applyCommands
import dev.basa.android.app.copyJsonObject
import dev.basa.android.shell.Route
import dev.basa.android.shell.Visit
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.ScrollChrome
import dev.basa.android.ui.feedback
import java.io.IOException
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.coroutines.resume
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.basa_ffi.VaultException
import uniffi.basa_ffi.FfiChangeEvent
import uniffi.basa_ffi.PageSession

class EditorException(message: String) : IOException(message)

private const val IMPORT_WAIT_MS = 15_000L
private const val RELOAD_RETRY_MS = 500L

internal data class EditorFormatState(
    val focused: Boolean = false,
    val marks: Set<String> = emptySet(),
    val href: String? = null,
    val block: String = "other",
    val canIndent: Boolean = false,
    val canOutdent: Boolean = false,
    val canUndo: Boolean = false,
    val canRedo: Boolean = false,
)

internal data class EditorToast(val message: String, val actionLabel: String?, val error: Boolean)

private fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    else -> (this as? ContextWrapper)?.baseContext?.findActivity()
}

/**
 * The app's side of the editor bridge for one page visit. Edits, commands and page changes run in the order they arrive;
 * the Rust core runs on a thread of its own.
 */
class EditorHost(
    internal val workspace: Workspace,
    visit: Visit,
    internal val services: EditorServices,
) : EditorPort, EditorMetrics, EditorWebView.Listener {
    private inner class AcceptedMutation(
        val active: PageSession,
        val generation: Int,
        val page: String,
        private val lifetime: EditorLifetime,
    ) {
        private var settled = false

        fun settle() {
            if (settled) return
            settled = true
            lifetime.settled()
        }
    }

    private fun acceptMutation(requirePage: String? = pageId): AcceptedMutation? {
        val active = session ?: return null
        val life = sessionLifetime ?: return null
        val page = openPage ?: return null
        if (requirePage != null && page != requirePage) return null
        if (!life.accept()) return null
        return AcceptedMutation(active, viewGeneration, page, life)
    }

    private fun transportLive(generation: Int, page: String): Boolean =
        !released && view != null && !rendererLost && viewGeneration == generation && openPage == page
    override val visitId: String = visit.id
    private val route: Route.Page = visit.route as Route.Page
    override val pageId: String = route.pageId
    override val scroll = ScrollChrome()

    internal inner class ReplyGuard(private val reply: (Any?, String?) -> Unit) {
        private val done = AtomicBoolean(false)

        init {
            guards.add(this)
        }

        fun answer(value: Any?, error: String? = null) {
            if (!done.compareAndSet(false, true)) return
            guards.remove(this)
            try {
                reply(value, error)
            } catch (_: Throwable) {
                // The transport is gone; the request has still been resolved exactly once.
            }
        }
    }

    internal class EditorDialog(val token: Long, val request: JSONObject, val guard: ReplyGuard)

    internal var failure by mutableStateOf<String?>(null)
        private set
    internal var saveFailure by mutableStateOf<String?>(null)
        private set
    internal var commandFailure by mutableStateOf<String?>(null)
        private set
    internal var conflict by mutableStateOf<EditConflict?>(null)
        private set
    internal var recoveryDraft by mutableStateOf<DraftIdentity?>(null)
        private set
    internal val recoveryMs: Long? get() = recoveryDraft?.savedAt
    internal var toast by mutableStateOf<EditorToast?>(null)
        private set
    internal var dialog by mutableStateOf<EditorDialog?>(null)
        private set
    internal var formatState by mutableStateOf(EditorFormatState())
        private set
    internal var titleDraft by mutableStateOf<String?>(null)
        private set
    internal var keptDraft by mutableStateOf(false)
        private set
    internal var verifiedDraft by mutableStateOf<String?>(null)
        private set
    internal var inputHeld by mutableStateOf(false)
        private set
    internal var viewGeneration by mutableStateOf(0)
        private set
    internal var renderedPageId by mutableStateOf<String?>(null)
        private set

    val loading: Boolean get() = renderedPageId != pageId
    val draftLeaveReady: Boolean get() = keptDraft && verifiedDraft != null

    private val state = EditState()
    private val bridge = EditorBridge(this)
    private val queue = EditorQueue(workspace.scope, state, workspace::message, ::handleQueueFailure)
    private val flushGate = Mutex()
    private val guards = HashSet<ReplyGuard>()
    private val answers = HashMap<Int, CompletableDeferred<Any?>>()
    private var nextId = 0
    private var view: EditorWebView? = null
    private var released = false
    private var mounted = false
    private var startReady = false
    private var readyReceived = false
    private var openPending = false
    private var openPage: String? = null
    private var openToken = 0L
    private var session: PageSession? = null
    private var sessionLifetime: EditorLifetime? = null
    private var initialLocatorUsed = false
    private var rendererLost = false
    private var viewFailed = false
    private var draggingBlock = false
    private var lastScrollTop = 0.0
    private var reportedTop: Double? = null
    private var toastGuard: ReplyGuard? = null
    private var toastTimer: Job? = null
    private var dialogToken = 0L
    private var metricsWaiter: CompletableDeferred<JSONObject>? = null
    private var reloadRetryScheduled = false
    private var reloadRetries = 0
    private var printAdapter: PrintDocumentAdapter? = null
    private val earlyPages = LinkedHashSet<String>()
    private val earlyFiles = LinkedHashSet<String>()
    private var recheckQueued = false
    private var inputHolds = 0

    private data class UndeliveredAck(
        val active: PageSession,
        val scope: AckScope,
        val ack: JSONObject,
        val replies: List<JSONObject>,
    )

    private var undeliveredAck: UndeliveredAck? = null

    internal fun appString(id: Int, vararg args: Any): String =
        if (args.isEmpty()) workspace.application.getString(id) else workspace.application.getString(id, *args)

    internal fun publish() {
        saveFailure = state.saveFailure
        commandFailure = state.commandFailure
        conflict = state.conflict
        keptDraft = state.keptDraft
        verifiedDraft = state.verifiedDraft
    }

    /** A failed change is already shown as a save failure; other failures are reported and the page reloaded when idle. */
    private fun handleQueueFailure(error: Throwable, lostChange: Boolean) {
        if (error is CancellationException) throw error
        if (released) return
        if (!lostChange) {
            workspace.report(error)
            if (state.needsReload) scheduleReloadRetry()
        }
        publish()
    }

    fun mount(view: EditorWebView) {
        if (released) return
        openToken += 1
        abortAnswers(appString(R.string.foundation_editor_unavailable))
        this.view = view
        mounted = true
        startReady = false
        readyReceived = false
        rendererLost = false
        viewFailed = false
        openPending = false
        openPage = null
        renderedPageId = null
        failure = null
        draggingBlock = false
        openWhenReady()
    }

    private fun openWhenReady() {
        if (released || !mounted || !startReady || openPage != null || openPending) return
        openPending = true
        queue.enqueue {
            try {
                openCurrentPage()
            } finally {
                openPending = false
            }
        }
    }

    /** How much of the page's top and bottom the shell's bars cover, in dp, which are the web view's CSS pixels. */
    fun setInsets(top: Float, bottom: Float) {
        if (scroll.topInset == top && scroll.bottomInset == bottom) return
        scroll.setInsets(top, bottom)
        if (released || !startReady || view == null) return
        workspace.scope.launch(Dispatchers.Main.immediate) {
            try {
                sendInsets()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                // The view went away. Opening the page in the next one sends the insets again.
                Log.w("Basa", "The page did not take the bars' insets", error)
            }
        }
    }

    private suspend fun sendInsets() {
        send(
            JSONObject().put("type", "chrome")
                .put("top", scroll.topInset.toDouble()).put("bottom", scroll.bottomInset.toDouble()),
        )
    }

    private suspend fun openCurrentPage() {
        val canOpen = withContext(Dispatchers.Main.immediate) {
            !released && startReady && view != null
        }
        if (!canOpen) return
        val token = withContext(Dispatchers.Main.immediate) { ++openToken }
        var pendingSession: PageSession? = null
        try {
            val prefs = workspace.editorPreferences()
            val alive = withContext(Dispatchers.Main.immediate) {
                if (released || !startReady || view == null || token != openToken) {
                    false
                } else {
                    applyTextZoom()
                    send(JSONObject().put("type", "preferencesChanged").put("values", prefs))
                    send(JSONObject().put("type", "formatBar").put("enabled", true))
                    sendInsets()
                    true
                }
            }
            if (!alive) return
            val fresh = withContext(Dispatchers.Main.immediate) {
                !initialLocatorUsed && workspace.navigator.consumeFresh(visitId)
            }
            val revealTarget = withContext(Dispatchers.Main.immediate) {
                workspace.navigator.revealTask?.takeIf { it.pageId == pageId }
            }
            val find = if (!initialLocatorUsed) route.find else null
            val anchor = if (!initialLocatorUsed) route.anchor else null
            val restore = if (find == null && anchor == null && revealTarget == null && !fresh) restoreView() else null

            workspace.awaitPageFlush(pageId, this)
            var nextSession: PageSession? = null
            val (load, mirror, kept) = workspace.perform { vault ->
                val next = vault.openPage(pageId)
                nextSession = next
                val loaded = editorObject(next.load())
                val mirrored = vault.mirrorJson()
                val keptAside = next.keptAsideDraft()?.let { DraftIdentity(it.savedAt, it.digest) }
                Triple(loaded, mirrored, keptAside)
            }
            val opened = nextSession
            pendingSession = opened
            if (opened == null || released || token != openToken) {
                discardSession(opened)
                return
            }
            validateLoad(load)
            val previous = withContext(Dispatchers.Main.immediate) {
                if (released || token != openToken) {
                    null
                } else {
                    services.reset()
                    val old = session
                    val oldLifetime = sessionLifetime
                    session = opened
                    sessionLifetime = EditorLifetime(
                        enterWorkspace = workspace::enterEditorWrite,
                        leaveWorkspace = workspace::leaveEditorWrite,
                        closeSession = { closeSession(opened) },
                    )
                    if (old != null && old !== opened) old to oldLifetime else null
                }
            }
            if (released || token != openToken) {
                if (previous != null) previous.second?.release() ?: closeSession(previous.first)
                val assigned = withContext(Dispatchers.Main.immediate) {
                    if (session === opened) {
                        sessionLifetime?.release()
                        sessionLifetime = null
                        session = null
                        true
                    } else {
                        false
                    }
                }
                if (!assigned) discardSession(opened)
                pendingSession = null
                return
            }
            pendingSession = null
            if (previous != null) {
                previous.second?.release() ?: closeSession(previous.first)
            }

            if (released || token != openToken) {
                discardSession(opened)
                return
            }
            withContext(Dispatchers.Main.immediate) {
                renderedPageId = null
                sendMirror(mirror)
                val message = copyJsonObject(load)
                if (fresh) message.put("fresh", true)
                if (find != null) message.put("find", find)
                if (anchor != null) message.put("anchor", anchor)
                if (restore != null) message.put("restore", restore)
                send(message)
                initialLocatorUsed = true
                openPage = pageId
                state.needsReload = false
                undeliveredAck = null
                state.keptDraft = false
                state.draftId = null
                state.verifiedDraft = null
                state.verifiedDraftId = null
                state.saveFailure = null
                state.conflict = null
                state.commandFailure = null
                publish()
                failure = null
                recoveryDraft = kept
                titleDraft = null
                lastScrollTop = 0.0
                reportedTop = null
                draggingBlock = false
                scroll.reset()
                reloadRetries = 0
                formatState = EditorFormatState()
                val pages = earlyPages.toList()
                earlyPages.clear()
                val files = earlyFiles.toList()
                earlyFiles.clear()
                if (pages.isNotEmpty()) {
                    send(JSONObject().put("type", "pageHtmlChanged").put("pageIds", JSONArray(pages)))
                }
                if (files.isNotEmpty()) {
                    send(JSONObject().put("type", "filesChanged").put("paths", JSONArray(files)))
                }
                if (pages.isNotEmpty() || files.isNotEmpty()) reconcileSession(recheck = true)
                if (revealTarget != null) {
                    val answer = send(
                        JSONObject().put("type", "revealTask").put("pageId", pageId).put("index", revealTarget.index.toInt()),
                    )
                    if (answer == true) workspace.navigator.consumeTask(revealTarget)
                }
            }
        } catch (error: CancellationException) {
            discardSession(pendingSession)
            throw error
        } catch (error: Throwable) {
            discardSession(pendingSession)
            withContext(Dispatchers.Main.immediate) {
                if (!released && token == openToken) {
                    openPage = null
                    failure = workspace.message(error)
                }
            }
        }
    }

    private suspend fun discardSession(target: PageSession?) {
        if (target == null) return
        withContext(NonCancellable + Dispatchers.Main.immediate) {
            if (session === target) {
                session = null
                sessionLifetime = null
            }
        }
        withContext(NonCancellable + Dispatchers.IO) { runCatching { target.close() } }
    }

    private fun closeSession(target: PageSession) {
        workspace.application.processScope.launch(Dispatchers.IO) { runCatching { target.close() } }
    }

    private fun restoreView(): JSONObject? {
        val saved = workspace.navigator.viewFor(visitId) ?: return null
        val result = JSONObject().put("scrollTop", saved.scrollTop.toDouble())
        val from = saved.selectionFrom
        val to = saved.selectionTo
        if (from != null && to != null) {
            result.put("selection", JSONObject().put("from", from).put("to", to))
        }
        return result
    }

    /** The page's conflict copies as of the last load the editor was given. */
    private var conflictCopies: Set<String> = emptySet()

    private fun validateLoad(load: JSONObject) {
        if (load.optString("type") != "loadPage" || load.optString("pageId") != pageId ||
            load.opt("revision") !is String || load.opt("doc") !is JSONObject || load.opt("readOnly") !is Boolean
        ) {
            throw EditorException(appString(R.string.foundation_editor_malformed))
        }
        val generation = load.opt("generation") as? Number
            ?: throw EditorException(appString(R.string.foundation_editor_malformed))
        val value = generation.toDouble()
        if (!value.isFinite() || value < 0.0 || value != value.toLong().toDouble()) {
            throw EditorException(appString(R.string.foundation_editor_malformed))
        }
        conflictCopies = conflictCopiesOf(load)
    }

    private fun applyTextZoom() {
        val zoom = (workspace.application.resources.configuration.fontScale * 100f).roundToInt().coerceAtLeast(50)
        view?.settings?.textZoom = zoom
    }

    private suspend fun sendMirror(raw: String) {
        val pages = try {
            JSONTokener(raw).nextValue() as? JSONArray
        } catch (_: Exception) {
            null
        } ?: throw EditorException(appString(R.string.foundation_editor_malformed))
        sendMirror(pages)
    }

    private suspend fun sendMirror(pages: JSONArray) {
        send(JSONObject().put("type", "mirror").put("pages", pages))
        val draft = titleDraft
        if (draft != null) {
            var found = false
            var matched = false
            for (index in 0 until pages.length()) {
                val item = pages.optJSONObject(index) ?: continue
                if (item.optString("id") == pageId) {
                    found = true
                    if (item.opt("title") is String && item.optString("title") == draft) matched = true
                }
            }
            if (!found || matched) titleDraft = null
        }
    }

    private suspend fun sendCurrentMirror() {
        val raw = workspace.perform { it.mirrorJson() }
        sendMirror(raw)
    }

    internal fun enqueueWrite(message: JSONObject) {
        val requestId = message.opt("requestId") as? String ?: ""
        val page = message.opt("pageId") as? String
        val hold = if (requestId.isNotEmpty() && page == pageId && openPage == page) {
            acceptMutation()
        } else {
            null
        }
        queue.enqueueChange {
            if (hold == null) {
                throw EditorException(
                    appString(
                        if (requestId.isEmpty()) R.string.foundation_editor_no_ack
                        else R.string.foundation_editor_page_changed,
                    ),
                )
            }
            try {
                writeMessage(message, hold, requestId)
            } finally {
                withContext(NonCancellable + Dispatchers.Main.immediate) { hold.settle() }
            }
        }
    }

    private suspend fun settleUnappliedPatches(replies: List<JSONObject>, active: PageSession) {
        var owed = false
        for (reply in replies) {
            when (reply.optString("type")) {
                "patch" -> {
                    val to = reply.opt("toRevision") as? String
                    if (to != null) {
                        try {
                            withContext(NonCancellable) {
                                workspace.perform { active.patchResult(to, false) }
                            }
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Throwable) {
                            workspace.report(error)
                        }
                    }
                    owed = true
                }
                "reload" -> owed = true
            }
        }
        if (owed) {
            withContext(Dispatchers.Main.immediate) {
                state.needsReload = true
                publish()
            }
        }
    }

    private suspend fun writeMessage(message: JSONObject, hold: AcceptedMutation, requestId: String) {
        val active = hold.active
        val generation = hold.generation
        val page = hold.page
        val replies = workspace.perform { active.write(message.toString()).map(::editorObject) }
        val ack = replies.firstOrNull() ?: throw EditorException(appString(R.string.foundation_editor_no_ack))
        if (!state.applyAck(ack, requestId, appString(R.string.foundation_editor_save_unknown))) {
            throw EditorException(appString(R.string.foundation_editor_no_ack))
        }
        if (ack.optString("outcome") == "applied" || ack.optString("outcome") == "merged") reloadRetries = 0
        withContext(Dispatchers.Main.immediate) { publish() }
        val live = withContext(Dispatchers.Main.immediate) { transportLive(generation, page) }
        if (!live) {
            settleUnappliedPatches(replies.drop(1), active)
            workspace.refresh()
            return
        }
        try {
            send(ack)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            if (withContext(Dispatchers.Main.immediate) { transportLive(generation, page) }) {
                withContext(Dispatchers.Main.immediate) {
                    undeliveredAck = UndeliveredAck(
                        active,
                        AckScope(generation, page, requestId),
                        ack,
                        replies,
                    )
                    state.needsReload = true
                    publish()
                }
                workspace.refresh()
                throw EditorException(workspace.message(error))
            }
            settleUnappliedPatches(replies.drop(1), active)
            workspace.refresh()
            return
        }
        deliverReplyTail(replies.drop(1), active, generation, page)
        workspace.refresh()
    }

    private suspend fun deliverReplyTail(
        replies: List<JSONObject>,
        active: PageSession,
        generation: Int,
        page: String,
    ) {
        var appliedPatch = false
        var index = 0
        while (index < replies.size) {
            val reply = replies[index]
            if (!withContext(Dispatchers.Main.immediate) { transportLive(generation, page) }) {
                settleUnappliedPatches(replies.drop(index), active)
                break
            }
            try {
                if (accept(reply, active)) appliedPatch = true
                index += 1
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                // The write is saved; only the editor's copy is behind, so the rest waits for a reload.
                val live = withContext(Dispatchers.Main.immediate) { transportLive(generation, page) }
                settleUnappliedPatches(replies.drop(if (live) index + 1 else index), active)
                if (live) {
                    state.needsReload = true
                    workspace.report(error)
                }
                break
            }
        }
        val liveAfter = withContext(Dispatchers.Main.immediate) { transportLive(generation, page) }
        if (liveAfter && appliedPatch && state.conflict == null) reconcileSession(recheck = false)
        if (withContext(Dispatchers.Main.immediate) { transportLive(generation, page) } && state.needsReload) {
            reloadWhenClean(active)
        }
    }

    internal fun enqueueExecute(message: JSONObject) {
        val hold = acceptMutation()
        queue.enqueueChange {
            if (hold == null) {
                if (!withContext(Dispatchers.Main.immediate) { released }) {
                    throw EditorException(appString(R.string.foundation_editor_page_changed))
                }
                return@enqueueChange
            }
            try {
                executeMessage(message, hold)
            } finally {
                withContext(NonCancellable + Dispatchers.Main.immediate) { hold.settle() }
            }
        }
    }

    private suspend fun executeMessage(message: JSONObject, hold: AcceptedMutation) {
        val original = message.toString()
        val (resultJson, mirror) = workspace.perform { vault ->
            vault.execute(original) to vault.mirrorJson()
        }
        val result = editorObject(resultJson)
        if (result.optString("type") != "commandResult") {
            throw EditorException(appString(R.string.foundation_editor_malformed))
        }
        val commandId = message.opt("commandId") as? String
        if (commandId != null && result.opt("commandId") is String && result.optString("commandId") != commandId) {
            throw EditorException(appString(R.string.foundation_editor_malformed))
        }
        if (result.opt("ok") != true) {
            state.commandFailure = result.optString("error").ifEmpty { appString(R.string.foundation_editor_refused) }
        } else {
            state.commandFailure = null
        }
        withContext(Dispatchers.Main.immediate) { publish() }
        if (withContext(Dispatchers.Main.immediate) { transportLive(hold.generation, hold.page) }) {
            try {
                send(result)
                sendMirror(mirror)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                if (withContext(Dispatchers.Main.immediate) { transportLive(hold.generation, hold.page) }) {
                    withContext(Dispatchers.Main.immediate) {
                        state.needsReload = true
                        publish()
                    }
                    workspace.refresh()
                    throw EditorException(workspace.message(error))
                }
            }
        }
        if (withContext(Dispatchers.Main.immediate) { transportLive(hold.generation, hold.page) }) {
            reconcileSession(recheck = false)
        }
        workspace.refresh()
    }

    internal fun enqueueResync(resyncPageId: String) {
        if (resyncPageId != pageId) return
        queue.enqueue {
            if (released || openPage == null) return@enqueue
            sendCurrentMirror()
            reconcileSession(recheck = true)
        }
    }

    private suspend fun accept(message: JSONObject, active: PageSession): Boolean {
        return when (val type = message.opt("type") as? String) {
            "patch" -> {
                val to = message.opt("toRevision") as? String
                    ?: throw EditorException(appString(R.string.foundation_editor_malformed))
                var decision = PatchDecision(false, true)
                var failure: Throwable? = null
                try {
                    val reply = send(message, 5_000L) as? JSONObject
                    decision = patchDecision(reply)
                } catch (error: CancellationException) {
                    failure = error
                } catch (error: Throwable) {
                    failure = error
                }
                try {
                    withContext(NonCancellable) {
                        workspace.perform { active.patchResult(to, decision.applied) }
                    }
                } catch (error: CancellationException) {
                    if (failure == null) failure = error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
                if (decision.reloadOwed) state.needsReload = true
                failure?.let { throw it }
                decision.applied
            }
            "reload" -> {
                state.needsReload = true
                false
            }
            "conflictCopies" -> {
                val copies = message.optJSONArray("copies")
                val names = ArrayList<String>()
                if (copies != null) {
                    for (index in 0 until copies.length()) {
                        (copies.opt(index) as? String)?.takeIf { it.isNotEmpty() }?.let { names.add(it) }
                    }
                }
                if (names.isNotEmpty()) {
                    workspace.notice(appString(R.string.foundation_conflict_file) + ": " + names.joinToString(", "))
                }
                false
            }
            null -> throw EditorException(appString(R.string.foundation_editor_malformed))
            else -> throw EditorException(appString(R.string.foundation_editor_malformed))
        }
    }

    private suspend fun reconcileSession(recheck: Boolean = true) {
        if (released) return
        val active = session ?: return
        if (openPage == null || state.conflict != null) return
        var remaining = if (recheck) 2 else 1
        while (remaining > 0) {
            remaining -= 1
            if (released || state.conflict != null) break
            val raw = workspace.perform { active.externalChange() } ?: break
            val applied = accept(editorObject(raw), active)
            if (!applied) break
        }
        if (state.needsReload && state.conflict == null) reloadWhenClean(active)
    }

    private suspend fun reloadWhenClean(active: PageSession) {
        if (released || state.conflict != null || openPage != pageId) return
        val target = withContext(Dispatchers.Main.immediate) { view }
        val generation = withContext(Dispatchers.Main.immediate) { viewGeneration }
        val hadFocus = target != null && withContext(Dispatchers.Main.immediate) {
            target.isFocused && !released && !workspace.navigator.navigating && workspace.navigator.sheet == null
        }
        // Holding input clears focus, which ends a Hangul syllable half typed. The editor is asked first: it answers
        // dirty while it composes or holds unsaved text, and the keyboard is then left alone until later.
        if (hadFocus && !editorIdle()) {
            scheduleReloadRetry()
            return
        }
        val captured = if (hadFocus) captureEditorFocus(target!!) else false
        var applied = false
        try {
            withInputHeld { applied = reloadWhenCleanLocked(active) }
        } finally {
            if (!applied && captured && target != null) {
                val restore = withContext(NonCancellable + Dispatchers.Main.immediate) {
                    !released && view === target && viewGeneration == generation &&
                        openPage == pageId && session === active &&
                        !workspace.navigator.navigating && workspace.navigator.sheet == null &&
                        target.isAttachedToWindow && target.hasWindowFocus()
                }
                if (restore) {
                    withContext(NonCancellable + Dispatchers.Main.immediate) { target.requestFocus() }
                    restoreEditorFocus(target)
                }
            }
        }
    }

    private suspend fun editorIdle(): Boolean {
        val reply = try {
            send(JSONObject().put("type", "flush").put("pageId", pageId), 5_000L) as? JSONObject
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            null
        }
        return reply != null && reply.opt("dirty") == false && reply.isNull("requestId")
    }

    private suspend fun captureEditorFocus(target: EditorWebView): Boolean {
        val script = """(function () {
          var a = document.activeElement;
          if (!a || a === document.body || typeof a.focus !== 'function') return false;
          var selection = null;
          try {
            var s = window.getSelection();
            if (s && s.rangeCount > 0) selection = s.getRangeAt(0).cloneRange();
          } catch (_) {}
          window.__basaFocus = { element: a, selection: selection, scrollTop: a.scrollTop };
          return true;
        })()"""
        val raw = withTimeoutOrNull(500L) {
            suspendCancellableCoroutine<String?> { continuation ->
                try {
                    target.evaluateJavascript(script) { value ->
                        if (continuation.isActive) continuation.resume(value)
                    }
                } catch (_: Throwable) {
                    if (continuation.isActive) continuation.resume(null)
                }
            }
        } ?: return false
        return raw.trim() == "true"
    }

    private suspend fun restoreEditorFocus(target: EditorWebView) {
        val script = """(function () {
          var held = window.__basaFocus;
          window.__basaFocus = null;
          if (!held || !held.element || !held.element.isConnected) return false;
          try { held.element.focus({ preventScroll: true }); } catch (_) {
            try { held.element.focus(); } catch (_) {}
          }
          if (held.selection) {
            try {
              var s = window.getSelection();
              if (s) { s.removeAllRanges(); s.addRange(held.selection); }
            } catch (_) {}
          }
          if (typeof held.scrollTop === 'number') held.element.scrollTop = held.scrollTop;
          return true;
        })()"""
        withTimeoutOrNull(500L) {
            suspendCancellableCoroutine<Unit> { continuation ->
                try {
                    target.evaluateJavascript(script) {
                        if (continuation.isActive) continuation.resume(Unit)
                    }
                } catch (_: Throwable) {
                    if (continuation.isActive) continuation.resume(Unit)
                }
            }
        }
    }

    private suspend fun <T> withInputHeld(block: suspend () -> T): T {
        var acquired = false
        var first = false
        try {
            first = withContext(NonCancellable + Dispatchers.Main.immediate) {
                val entering = inputHolds == 0
                inputHolds += 1
                acquired = true
                if (entering) {
                    inputHeld = true
                    view?.let { target ->
                        target.clearFocus()
                        target.isFocusable = false
                        target.isFocusableInTouchMode = false
                    }
                }
                entering
            }
            if (first) finishComposition()
            return block()
        } finally {
            if (acquired) {
                withContext(NonCancellable + Dispatchers.Main.immediate) {
                    if (inputHolds > 0) inputHolds -= 1
                    if (inputHolds == 0) {
                        inputHeld = false
                        view?.let { target ->
                            target.isFocusable = true
                            target.isFocusableInTouchMode = true
                        }
                    }
                }
            }
        }
    }

    private suspend fun reloadWhenCleanLocked(active: PageSession): Boolean {
        val before = withContext(Dispatchers.Main.immediate) { queue.snapshot() }
        val reply = try {
            send(JSONObject().put("type", "flush").put("pageId", pageId), 5_000L) as? JSONObject
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            return false
        }
        val dirty = reply?.opt("dirty") as? Boolean ?: true
        val requestId = if (reply == null || !reply.has("requestId") || reply.isNull("requestId")) {
            null
        } else {
            reply.opt("requestId") as? String
        }
        val clean = withContext(Dispatchers.Main.immediate) {
            !dirty && requestId == null && queue.snapshot() == before && queue.pending == 1 &&
                state.saveFailure == null && state.commandFailure == null && state.conflict == null &&
                services.pendingImports == 0
        }
        if (!clean) {
            val worthRetry = !dirty && requestId == null && withContext(Dispatchers.Main.immediate) {
                state.saveFailure == null && state.commandFailure == null && state.conflict == null &&
                    (queue.snapshot() != before || queue.pending > 1)
            }
            if (worthRetry || dirty || requestId != null) {
                val blocked = withContext(Dispatchers.Main.immediate) {
                    state.saveFailure != null || state.commandFailure != null || state.conflict != null
                }
                if (!blocked) scheduleReloadRetry()
            }
            return false
        }
        val generation = withContext(Dispatchers.Main.immediate) { viewGeneration to openToken }
        val revalidated = try {
            val beforeAgain = withContext(Dispatchers.Main.immediate) { queue.snapshot() }
            val again = send(JSONObject().put("type", "flush").put("pageId", pageId), 5_000L) as? JSONObject
            withContext(Dispatchers.Main.immediate) {
                again != null &&
                    again.opt("dirty") == false &&
                    (!again.has("requestId") || again.isNull("requestId")) &&
                    queue.snapshot() == beforeAgain &&
                    queue.pending == 1 &&
                    state.saveFailure == null && state.commandFailure == null && state.conflict == null &&
                    services.pendingImports == 0 &&
                    !released && openPage == pageId && session === active
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            false
        }
        if (!revalidated) {
            scheduleReloadRetry()
            return false
        }
        return try {
            val load = workspace.perform { editorObject(active.load()) }
            validateLoad(load)
            val stillCurrent = withContext(Dispatchers.Main.immediate) {
                !released && openPage == pageId && session === active && (viewGeneration to openToken) == generation
            }
            if (!stillCurrent) return false
            send(load)
            withContext(Dispatchers.Main.immediate) {
                state.needsReload = false
                reloadRetries = 0
            }
            true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            false
        }
    }

    private fun scheduleReloadRetry() {
        if (released || reloadRetryScheduled || reloadRetries >= 20) return
        reloadRetryScheduled = true
        reloadRetries += 1
        workspace.scope.launch {
            // A pause, so that a word being typed does not use up the retries at once.
            delay(RELOAD_RETRY_MS)
            if (released) return@launch
            queue.enqueue {
                reloadRetryScheduled = false
                if (released || !state.needsReload || state.conflict != null || state.saveFailure != null || state.commandFailure != null) {
                    return@enqueue
                }
                val active = session ?: return@enqueue
                reloadWhenClean(active)
            }
        }
    }

    override suspend fun flush() = flushGate.withLock { flushLocked() }

    private suspend fun deliverUndeliveredAck() {
        val pending = withContext(Dispatchers.Main.immediate) { undeliveredAck } ?: return
        val matches = withContext(Dispatchers.Main.immediate) {
            val active = session
            val live = active != null && transportLive(pending.scope.generation, pending.scope.page)
            ackScopeMatches(
                pending.scope,
                pending.active,
                active,
                viewGeneration,
                openPage,
                pending.scope.requestId,
            ) && live
        }
        if (!matches) {
            withContext(Dispatchers.Main.immediate) {
                if (undeliveredAck === pending) undeliveredAck = null
            }
            return
        }
        try {
            send(pending.ack)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            if (!withContext(Dispatchers.Main.immediate) { transportLive(pending.scope.generation, pending.scope.page) }) {
                withContext(Dispatchers.Main.immediate) {
                    if (undeliveredAck === pending) undeliveredAck = null
                }
                settleUnappliedPatches(pending.replies.drop(1), pending.active)
                return
            }
            throw EditorException(workspace.message(error))
        }
        withContext(Dispatchers.Main.immediate) {
            if (undeliveredAck === pending) undeliveredAck = null
            state.saveFailure = null
            publish()
        }
        deliverReplyTail(
            pending.replies.drop(1),
            pending.active,
            pending.scope.generation,
            pending.scope.page,
        )
        workspace.refresh()
    }

    private suspend fun flushLocked(allowDraftLeave: Boolean = false) {
        if (released) throw EditorException(appString(R.string.foundation_editor_unavailable))
        val page = openPage
        if (page == null) {
            if (rendererLost) throw EditorException(failure ?: appString(R.string.foundation_editor_stopped))
            return
        }
        deliverUndeliveredAck()
        awaitPendingImports()
        withInputHeld {
            var checkedKeptDraft = false
            for (round in 0 until 20) {
                awaitPendingImports()
                withContext(Dispatchers.Main.immediate) { queue.awaitIdle() }
                val importsBefore = services.importRevision
                val before = withContext(Dispatchers.Main.immediate) { queue.snapshot() }
                val reply = send(JSONObject().put("type", "flush").put("pageId", page), 5_000L) as? JSONObject
                withContext(Dispatchers.Main.immediate) { queue.awaitIdle() }
                awaitPendingImports()
                if (services.importRevision != importsBefore) continue
                val step = withContext(Dispatchers.Main.immediate) {
                    val verdict = if (reply == null) {
                        FlushVerdict.Refuse(appString(R.string.foundation_save_confirm))
                    } else {
                        state.flushVerdict(
                            reply,
                            before,
                            checkedKeptDraft,
                            appString(R.string.foundation_editor_malformed),
                            appString(R.string.foundation_conflict_title),
                            appString(R.string.foundation_save_confirm),
                        )
                    }
                    publish()
                    flushStep(
                        verdict,
                        allowDraftLeave,
                        state.saveFailure,
                        appString(R.string.foundation_save_failed),
                    )
                }
                when (step) {
                    is FlushStep.Saved -> {
                        withContext(Dispatchers.Main.immediate) { storeView(reply) }
                        return@withInputHeld
                    }
                    is FlushStep.LeaveWithLocalDraft -> {
                        withContext(Dispatchers.Main.immediate) { reloadSavedKeepingDraft(page) }
                        return@withInputHeld
                    }
                    is FlushStep.Retry -> checkedKeptDraft = step.checkedKeptDraft
                    is FlushStep.Refuse -> throw EditorException(step.message)
                }
            }
            throw EditorException(appString(R.string.foundation_editor_pending))
        }
    }

    private suspend fun awaitPendingImports() {
        if (services.pendingImports == 0) return
        val drained = withTimeoutOrNull(IMPORT_WAIT_MS) {
            while (services.pendingImports > 0) delay(20L)
        }
        if (drained == null || services.pendingImports > 0) {
            throw EditorException(appString(R.string.foundation_editor_pending))
        }
    }

    internal fun importDone(body: JSONObject) {
        val importId = body.opt("importId") as? String ?: return
        val outcome = body.opt("outcome") as? String ?: return
        if (outcome !in setOf("inserted", "cancelled", "failed")) return
        services.endImport(importId)
    }

    private suspend fun finishComposition() {
        val target = withContext(Dispatchers.Main.immediate) { view } ?: return
        withContext(Dispatchers.Main.immediate) {
            try {
                target.clearFocus()
            } catch (_: Throwable) {
                // The view is going away; the DOM blur below still ends a composition in progress.
            }
            withTimeoutOrNull(1_000L) {
                suspendCancellableCoroutine<Unit> { continuation ->
                    try {
                        target.evaluateJavascript(
                            "(function(){var a=document.activeElement;if(a&&a.blur)a.blur();})()",
                        ) {
                            if (continuation.isActive) continuation.resume(Unit)
                        }
                    } catch (_: Throwable) {
                        if (continuation.isActive) continuation.resume(Unit)
                    }
                }
            }
        }
    }

    private fun storeView(reply: JSONObject?) {
        val viewState = reply?.optJSONObject("view") ?: return
        val top = (viewState.opt("scrollTop") as? Number)?.toDouble() ?: return
        if (!top.isFinite()) return
        lastScrollTop = top.coerceAtLeast(0.0)
        val selection = viewState.optJSONObject("selection")
        val from = (selection?.opt("from") as? Number)?.toInt()
        val to = (selection?.opt("to") as? Number)?.toInt()
        val pair = if (from != null && to != null) from to to else null
        workspace.navigator.updateView(visitId, lastScrollTop.toFloat(), pair)
    }

    private suspend fun reloadSavedKeepingDraft(page: String) {
        val active = session ?: throw EditorException(appString(R.string.foundation_editor_not_mounted))
        if (openPage != page) throw EditorException(appString(R.string.foundation_editor_page_changed))
        val priorFailure = withContext(Dispatchers.Main.immediate) { state.saveFailure }
            ?: throw EditorException(appString(R.string.foundation_save_confirm))
        val load = workspace.perform { editorObject(active.load()) }
        validateLoad(load)
        send(load)
        val before = withContext(Dispatchers.Main.immediate) { queue.snapshot() }
        val reply = send(JSONObject().put("type", "flush").put("pageId", page), 5_000L) as? JSONObject
            ?: throw EditorException(appString(R.string.foundation_save_confirm))
        withContext(Dispatchers.Main.immediate) { queue.awaitIdle() }
        val dirty = reply.opt("dirty") as? Boolean
            ?: throw EditorException(appString(R.string.foundation_editor_malformed))
        val requestId = if (!reply.has("requestId") || reply.isNull("requestId")) {
            null
        } else {
            reply.opt("requestId") as? String ?: throw EditorException(appString(R.string.foundation_editor_malformed))
        }
        val clean = withContext(Dispatchers.Main.immediate) {
            !dirty && requestId == null && queue.snapshot() == before && queue.pending == 0 &&
                state.saveFailure == priorFailure && state.conflict == null && services.pendingImports == 0
        }
        if (!clean) {
            // The editor already shows the saved page, so the kept text must be one tap away.
            offerKeptDraft(page)
            throw EditorException(appString(R.string.foundation_save_confirm))
        }
        withContext(Dispatchers.Main.immediate) {
            state.saveFailure = null
            state.keptDraft = false
            state.draftId = null
            state.verifiedDraft = null
            state.verifiedDraftId = null
            state.needsReload = false
            publish()
        }
        workspace.refresh()
    }

    /** Shows the prompt that restores the text set aside for this page, as opening the page does. */
    private suspend fun offerKeptDraft(page: String) {
        val active = session ?: return
        val kept = workspace.perform { active.keptAsideDraft() }?.let { DraftIdentity(it.savedAt, it.digest) } ?: return
        withContext(Dispatchers.Main.immediate) {
            if (!released && openPage == page) recoveryDraft = kept
        }
    }

    fun retrySave() {
        if (released) return
        workspace.scope.launch {
            try {
                workspace.flushEditor()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    fun leaveWithDraft() {
        if (released) return
        workspace.scope.launch {
            try {
                flushGate.withLock { flushLocked(allowDraftLeave = true) }
                if (!workspace.navigator.resumePendingDeparture()) {
                    if (workspace.navigator.canGoBack) workspace.navigator.back() else openPage?.let { offerKeptDraft(it) }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    fun recover(restore: Boolean) {
        if (released) return
        val draft = recoveryDraft ?: return
        queue.enqueue {
            if (released) return@enqueue
            val active = session ?: return@enqueue
            if (openPage != pageId || recoveryDraft != draft) return@enqueue
            try {
                if (restore) {
                    val known = conflictCopies
                    val load = workspace.perform {
                        editorObject(active.restoreKeptAsideAt(draft.savedAt, draft.digest))
                    }
                    validateLoad(load)
                    send(load)
                    val added = conflictCopies - known
                    withContext(Dispatchers.Main.immediate) {
                        if (added.isNotEmpty()) {
                            workspace.notice(appString(R.string.foundation_restore_conflict, added.joinToString(", ")))
                        }
                        recoveryDraft = null
                        state.saveFailure = null
                        state.commandFailure = null
                        state.keptDraft = false
                        state.draftId = null
                        state.verifiedDraft = null
                        state.verifiedDraftId = null
                        state.needsReload = false
                        publish()
                    }
                    workspace.refresh()
                } else {
                    workspace.perform { active.discardKeptAsideAt(draft.savedAt, draft.digest) }
                    withContext(Dispatchers.Main.immediate) { recoveryDraft = null }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                var refreshed = false
                var latest: DraftIdentity? = null
                try {
                    latest = workspace.perform { active.keptAsideDraft() }
                        ?.let { DraftIdentity(it.savedAt, it.digest) }
                    refreshed = true
                } catch (refreshError: CancellationException) {
                    throw refreshError
                } catch (_: Throwable) {
                    // Keep the current prompt when the draft list cannot be read.
                }
                if (refreshed) {
                    withContext(Dispatchers.Main.immediate) {
                        if (!released && openPage == pageId && recoveryDraft == draft) recoveryDraft = latest
                    }
                }
                workspace.report(error)
            }
        }
    }

    fun dismissRecovery() {
        recoveryDraft = null
    }

    fun discardEdits() {
        if (released) return
        val page = openPage ?: return
        queue.enqueue {
            if (released) return@enqueue
            val active = session ?: return@enqueue
            val proceed = withContext(Dispatchers.Main.immediate) {
                page == openPage && recoveryDraft == null &&
                    (state.saveFailure != null || state.commandFailure != null) && state.conflict == null
            }
            if (!proceed) return@enqueue
            val kept = withContext(Dispatchers.Main.immediate) { state.keptDraft }
            val keptId = withContext(Dispatchers.Main.immediate) { state.draftId }
            withInputHeld {
                try {
                    val load = workspace.perform {
                        if (kept) {
                            val expected = keptId
                                ?: throw EditorException(appString(R.string.foundation_save_failed))
                            active.discardKeptAsideAt(expected.savedAt, expected.digest)
                        }
                        editorObject(active.load())
                    }
                    validateLoad(load)
                    send(load)
                    withContext(Dispatchers.Main.immediate) {
                        state.keptDraft = false
                        state.draftId = null
                        state.verifiedDraft = null
                        state.verifiedDraftId = null
                        state.saveFailure = null
                        state.commandFailure = null
                        state.needsReload = false
                        publish()
                    }
                    workspace.refresh()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    if (kept) {
                        var refreshed = false
                        var latest: DraftIdentity? = null
                        try {
                            latest = workspace.perform { active.keptAsideDraft() }
                                ?.let { DraftIdentity(it.savedAt, it.digest) }
                            refreshed = true
                        } catch (refreshError: CancellationException) {
                            throw refreshError
                        } catch (_: Throwable) {
                            // Keep the failed save state when the draft list cannot be read.
                        }
                        withContext(Dispatchers.Main.immediate) {
                            if (!released && openPage == page) {
                                state.keptDraft = false
                                state.draftId = null
                                state.verifiedDraft = null
                                state.verifiedDraftId = null
                                publish()
                                if (refreshed && latest != null && recoveryDraft == null) recoveryDraft = latest
                            }
                        }
                    }
                    workspace.report(error)
                }
            }
        }
    }

    fun resolve(keepMine: Boolean) {
        if (released) return
        val current = state.conflict ?: return
        if (!current.saved || current.file.isEmpty() || current.request.isEmpty()) return
        queue.enqueue {
            if (released) return@enqueue
            val active = session ?: return@enqueue
            if (openPage != pageId) return@enqueue
            val live = withContext(Dispatchers.Main.immediate) { state.conflict } ?: return@enqueue
            if (!live.saved || live.request != current.request || live.file != current.file) return@enqueue
            try {
                val load = workspace.perform {
                    editorObject(if (keepMine) active.keepMine(live.file) else active.load())
                }
                validateLoad(load)
                send(load)
                withContext(Dispatchers.Main.immediate) {
                    if (state.conflict?.request == current.request) {
                        state.conflict = null
                        state.saveFailure = null
                        state.commandFailure = null
                        state.needsReload = false
                        publish()
                    }
                }
                workspace.refresh()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                // "Use mine" met another change: the vault wrote a new copy, which is the one to resolve now.
                val replaced = (error as? VaultException.WriteRefused)?.let { replacedConflictCopy(it.detail) }
                if (replaced != null) {
                    withContext(Dispatchers.Main.immediate) {
                        state.replaceConflictCopy(current.request, replaced)
                        publish()
                    }
                }
                workspace.report(error)
            }
        }
    }

    fun retry() {
        if (released) return
        failure = null
        if (rendererLost || viewFailed) {
            abortAnswers(appString(R.string.foundation_editor_unavailable))
            finishToastInternal(false)
            dialog?.let { it.guard.answer(null, null) }
            dialog = null
            metricsWaiter?.let { it.completeExceptionally(EditorException(appString(R.string.foundation_editor_unavailable))) }
            metricsWaiter = null
            guards.toList().forEach { it.answer(null, appString(R.string.foundation_editor_unavailable)) }
            rendererLost = false
            viewFailed = false
            startReady = false
            openPage = null
            renderedPageId = null
            view = null
            viewGeneration += 1
            return
        }
        if (openPage == null) openWhenReady()
    }

    override suspend fun selectedText(): String? {
        val target = withContext(Dispatchers.Main.immediate) {
            if (released || !startReady || loading || failure != null || openPage != pageId) null else view
        } ?: return null
        val raw = withContext(Dispatchers.Main.immediate) {
            suspendCancellableCoroutine<String?> { continuation ->
                try {
                    target.evaluateJavascript("String(window.getSelection() ?? '')") { result ->
                        if (continuation.isActive) continuation.resume(result)
                    }
                } catch (_: Throwable) {
                    if (continuation.isActive) continuation.resume(null)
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
        if (released || openPage != pageId || failure != null) return false
        val reply = send(
            JSONObject().put("type", "insertMarkdown").put("pageId", pageId).put("markdown", markdown),
        )
        return reply == true
    }

    override suspend fun fill(fields: JSONObject) {
        if (released || openPage != pageId) throw EditorException(appString(R.string.foundation_editor_page_changed))
        withInputHeld {
            flushGate.withLock {
                flushLocked()
                val command = copyJsonObject(fields)
                command.put("type", "page.applyTemplate")
                command.put("id", pageId)
                val now = System.currentTimeMillis()
                command.put("now", now)
                command.put("tzOffsetMinutes", TimeZone.getDefault().getOffset(now) / 60_000)
                withContext(Dispatchers.Main.immediate) {
                    queue.submit {
                        if (released || openPage != pageId) {
                            throw EditorException(appString(R.string.foundation_editor_page_changed))
                        }
                        val active = session ?: throw EditorException(appString(R.string.foundation_editor_not_mounted))
                        val generation = viewGeneration
                        val token = openToken
                        val (load, mirror) = workspace.perform { vault ->
                            vault.applyCommands(listOf(command))
                            editorObject(active.load()) to vault.mirrorJson()
                        }
                        validateLoad(load)
                        val stillCurrent = withContext(Dispatchers.Main.immediate) {
                            !released && openPage == pageId && session === active &&
                                viewGeneration == generation && openToken == token
                        }
                        if (!stillCurrent) throw EditorException(appString(R.string.foundation_editor_page_changed))
                        withContext(Dispatchers.Main.immediate) {
                            sendMirror(mirror)
                            val withFocus = copyJsonObject(load).put("focus", "start")
                            send(withFocus)
                            state.needsReload = false
                            state.saveFailure = null
                            state.keptDraft = false
                            state.draftId = null
                            state.verifiedDraft = null
                            state.verifiedDraftId = null
                            state.commandFailure = null
                            publish()
                            failure = null
                            renderedPageId = pageId
                        }
                        workspace.refresh()
                    }
                }
            }
        }
    }

    override suspend fun print(title: String) {
        if (released || openPage != pageId || !startReady || failure != null || loading) {
            throw EditorException(appString(R.string.foundation_print_unavailable))
        }
        flush()
        val target = withContext(Dispatchers.Main.immediate) { view }
            ?: throw EditorException(appString(R.string.foundation_editor_not_ready))
        val activity = target.context.findActivity()
            ?: throw EditorException(appString(R.string.foundation_editor_not_ready))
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
            if (printAdapter != null) throw EditorException(appString(R.string.foundation_print_failed))
            val inner = target.createPrintDocumentAdapter(sanitized)
            val tracked = object : PrintDocumentAdapter() {
                override fun onStart() = inner.onStart()
                override fun onLayout(
                    oldAttributes: PrintAttributes?,
                    newAttributes: PrintAttributes?,
                    cancellationSignal: CancellationSignal?,
                    callback: LayoutResultCallback?,
                    extras: Bundle?,
                ) {
                    inner.onLayout(oldAttributes, newAttributes, cancellationSignal, callback, extras)
                }
                override fun onWrite(
                    pages: Array<out PageRange>?,
                    destination: ParcelFileDescriptor?,
                    cancellationSignal: CancellationSignal?,
                    callback: WriteResultCallback?,
                ) {
                    inner.onWrite(pages, destination, cancellationSignal, callback)
                }
                override fun onFinish() {
                    try {
                        inner.onFinish()
                    } finally {
                        if (printAdapter === this) printAdapter = null
                    }
                }
            }
            printAdapter = tracked
            try {
                manager.print(sanitized, tracked, attributes)
            } catch (error: Throwable) {
                if (printAdapter === tracked) printAdapter = null
                throw error
            }
        }
    }

    override fun scrollToTop() {
        if (released || !mounted) return
        val page = openPage ?: return
        if (page != pageId || loading || failure != null || draggingBlock) return
        workspace.scope.launch {
            try {
                send(JSONObject().put("type", "scrollToTop").put("pageId", page))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    override fun revealTask(index: UInt) {
        if (released) return
        val page = openPage ?: return
        workspace.scope.launch {
            try {
                val reply = send(
                    JSONObject().put("type", "revealTask").put("pageId", page).put("index", index.toInt()),
                )
                if (reply == true) workspace.navigator.consumeTask(dev.basa.android.shell.TaskTarget(pageId, index))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    override fun changed(event: FfiChangeEvent) {
        if (released) return
        if (openPage == null) {
            earlyPages.addAll(event.changed)
            earlyPages.addAll(event.removed)
            earlyFiles.addAll(event.files)
            return
        }
        queue.enqueue {
            if (released || openPage == null) return@enqueue
            val pages = event.changed + event.removed
            if (pages.isNotEmpty()) {
                send(JSONObject().put("type", "pageHtmlChanged").put("pageIds", JSONArray(pages)))
            }
            if (event.files.isNotEmpty()) {
                send(JSONObject().put("type", "filesChanged").put("paths", JSONArray(event.files)))
            }
            sendCurrentMirror()
            scheduleRecheck()
        }
    }

    override fun reconcile() {
        if (released || openPage == null) return
        queue.enqueue {
            if (released || openPage == null) return@enqueue
            sendCurrentMirror()
            scheduleRecheck()
        }
    }

    private fun scheduleRecheck() {
        if (released || recheckQueued) return
        recheckQueued = true
        queue.enqueue {
            recheckQueued = false
            if (released || openPage == null) return@enqueue
            reconcileSession(recheck = true)
        }
    }

    override fun updateAppearance() {
        if (released) return
        workspace.scope.launch {
            try {
                val values = workspace.editorPreferences()
                withContext(Dispatchers.Main.immediate) {
                    if (released) return@withContext
                    applyTextZoom()
                    if (startReady && view != null) {
                        try {
                            send(JSONObject().put("type", "preferencesChanged").put("values", values))
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Throwable) {
                            workspace.report(error)
                        }
                    }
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
        openToken += 1
        mounted = false
        earlyPages.clear()
        earlyFiles.clear()
        formatState = EditorFormatState()
        val page = openPage
        openPage = null
        val target = view
        view = null
        startReady = false
        inputHeld = false
        undeliveredAck = null
        draggingBlock = false
        reloadRetryScheduled = false
        toastTimer?.cancel()
        toastTimer = null
        finishToastInternal(false)
        dialog?.let { it.guard.answer(null, null) }
        dialog = null
        metricsWaiter?.let { it.completeExceptionally(EditorException(appString(R.string.foundation_editor_unavailable))) }
        metricsWaiter = null
        abortAnswers(appString(R.string.foundation_editor_unavailable))
        guards.toList().forEach { it.answer(null, appString(R.string.foundation_editor_unavailable)) }
        guards.clear()
        if (target != null && page != null) {
            try {
                target.send(++nextId, JSONObject().put("type", "unloadPage").put("pageId", page))
            } catch (_: Throwable) {
                // The view is going away with this page.
            }
        }
        services.reset()
        printAdapter = null
        val closing = session
        val lifetime = sessionLifetime
        session = null
        sessionLifetime = null
        if (lifetime != null) lifetime.release() else if (closing != null) closeSession(closing)
    }

    override fun started(source: EditorWebView, error: String?) {
        if (released || source !== view) return
        if (error == null) {
            if (startReady) return
            startReady = true
            viewFailed = false
            failure = null
            openWhenReady()
        } else {
            startReady = false
            viewFailed = true
            failure = error
        }
    }

    override fun received(source: EditorWebView, message: JSONObject, reply: (Any?, String?) -> Unit) {
        val guard = ReplyGuard(reply)
        if (released || source !== view) {
            guard.answer(null, appString(R.string.foundation_editor_unavailable))
            return
        }
        bridge.dispatch(message, guard)
    }

    override fun answered(source: EditorWebView, id: Int, value: Any?, error: String?) {
        if (source !== view) return
        val pending = answers.remove(id) ?: return
        if (error == null) pending.complete(value) else pending.completeExceptionally(EditorException(error))
    }

    override fun processLost(source: EditorWebView) {
        if (released || source !== view) return
        openToken += 1
        rendererLost = true
        startReady = false
        formatState = EditorFormatState()
        openPage = null
        view = null
        renderedPageId = null
        draggingBlock = false
        val stopped = appString(R.string.foundation_editor_stopped)
        failure = stopped
        abortAnswers(stopped)
        finishToastInternal(false)
        dialog?.let { it.guard.answer(null, null) }
        dialog = null
        metricsWaiter?.let { it.completeExceptionally(EditorException(stopped)) }
        metricsWaiter = null
        guards.toList().forEach { it.answer(null, stopped) }
        guards.clear()
        services.reset()
        printAdapter = null
    }

    internal suspend fun send(message: JSONObject, timeoutMs: Long = 30_000L): Any? {
        val (id, answer) = withContext(Dispatchers.Main.immediate) {
            if (released) throw EditorException(appString(R.string.foundation_editor_unavailable))
            val target = view ?: throw EditorException(appString(R.string.foundation_editor_not_mounted))
            val requestId = ++nextId
            val deferred = CompletableDeferred<Any?>()
            answers[requestId] = deferred
            try {
                target.send(requestId, message)
            } catch (error: Throwable) {
                answers.remove(requestId)
                throw error
            }
            requestId to deferred
        }
        try {
            return withTimeout(timeoutMs) { answer.await() }
        } catch (_: TimeoutCancellationException) {
            throw EditorException(appString(R.string.foundation_editor_timeout))
        } finally {
            withContext(Dispatchers.Main.immediate) { answers.remove(id) }
        }
    }

    private fun abortAnswers(error: String) {
        val pending = answers.values.toList()
        answers.clear()
        val exception = EditorException(error)
        for (answer in pending) answer.completeExceptionally(exception)
    }

    internal suspend fun formatAction(action: String, fields: JSONObject? = null): Boolean {
        if (released) return false
        val page = withContext(Dispatchers.Main.immediate) {
            if (openPage != pageId || failure != null || loading) null else pageId
        } ?: return false
        val message = JSONObject()
        if (fields != null) {
            val keys = fields.keys()
            while (keys.hasNext()) {
                val key = keys.next()
                message.put(key, fields.get(key))
            }
        }
        message.put("type", "format")
        message.put("action", action)
        return try {
            if (page != pageId) return false
            val reply = send(message) as? JSONObject
            reply?.opt("ok") == true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            false
        }
    }

    internal fun askAssistantForPage() {
        if (released) return
        if (openPage != pageId || loading || failure != null) return
        workspace.askAssistant(pageId)
    }

    internal fun finishDialog(value: Any?) {
        val active = dialog ?: return
        dialog = null
        active.guard.answer(value, null)
    }

    internal fun finishToast(pressed: Boolean) = finishToastInternal(pressed)

    private fun finishToastInternal(pressed: Boolean) {
        toastTimer?.cancel()
        toastTimer = null
        val guard = toastGuard
        toastGuard = null
        toast = null
        guard?.answer(JSONObject().put("action", pressed), null)
    }

    internal fun requestDialog(body: JSONObject, guard: ReplyGuard) {
        if (dialog != null) {
            guard.answer(null, null)
            return
        }
        val request = body.optJSONObject("dialog")
        val kind = request?.opt("kind") as? String
        if (request == null || kind !in setOf("emoji", "source", "math", "confirm")) {
            guard.answer(null, appString(R.string.foundation_editor_malformed))
            return
        }
        dialogToken += 1
        dialog = EditorDialog(dialogToken, request, guard)
    }

    internal fun requestToast(body: JSONObject, guard: ReplyGuard) {
        val message = body.opt("message") as? String
        if (message == null || message.isEmpty()) {
            guard.answer(JSONObject().put("action", false), null)
            return
        }
        finishToastInternal(false)
        val label = body.opt("actionLabel") as? String
        val error = body.optString("tone") == "error"
        toast = EditorToast(message, label, error)
        toastGuard = guard
        view?.announceForAccessibility(message)
        toastTimer = workspace.scope.launch {
            try {
                delay(if (label != null) 8_000L else 4_000L)
            } catch (error: CancellationException) {
                throw error
            }
            withContext(Dispatchers.Main.immediate) { finishToastInternal(false) }
        }
    }

    internal fun requestConflictState(body: JSONObject, guard: ReplyGuard) {
        val request = body.opt("requestId") as? String
        val doc = body.optJSONObject("doc")
        val live = state.conflict
        val pageMatches = body.optString("pageId") == pageId && openPage == pageId
        val matches = session != null && live != null && pageMatches && request != null &&
            state.conflictCopyMatches(request, live.file) && doc != null
        val hold = if (matches) acceptMutation() else null
        if (!matches || hold == null || request == null || live == null || doc == null) {
            workspace.report(EditorException(appString(R.string.foundation_save_failed)))
            guard.answer(JSONObject().put("ok", false), null)
            return
        }
        val copy = live.file
        val docJson = doc.toString()
        val generation = hold.generation
        val page = hold.page
        workspace.scope.launch {
            try {
                val marked = queue.submit {
                    workspace.perform { hold.active.refreshConflictCopy(copy, docJson) }
                    withContext(Dispatchers.Main.immediate) {
                        if (state.conflict?.request == request && state.markConflictSaved(request)) {
                            publish()
                            true
                        } else {
                            false
                        }
                    }
                }
                if (withContext(Dispatchers.Main.immediate) { transportLive(generation, page) }) {
                    if (marked) {
                        guard.answer(JSONObject().put("ok", true).put("file", copy), null)
                    } else {
                        workspace.report(EditorException(appString(R.string.foundation_save_failed)))
                        guard.answer(JSONObject().put("ok", false), null)
                    }
                }
            } catch (error: CancellationException) {
                if (withContext(NonCancellable + Dispatchers.Main.immediate) { transportLive(generation, page) }) {
                    guard.answer(JSONObject().put("ok", false), null)
                }
                throw error
            } catch (error: Throwable) {
                if (withContext(Dispatchers.Main.immediate) { transportLive(generation, page) }) {
                    workspace.report(error)
                    guard.answer(JSONObject().put("ok", false), null)
                }
            } finally {
                withContext(NonCancellable + Dispatchers.Main.immediate) { hold.settle() }
            }
        }
    }

    internal fun handleFormatState(body: JSONObject) {
        val marks = HashSet<String>()
        body.optJSONObject("marks")?.let { objectValue ->
            val keys = objectValue.keys()
            while (keys.hasNext()) {
                val key = keys.next()
                if (objectValue.opt(key) == true) marks.add(key)
            }
        }
        formatState = EditorFormatState(
            focused = body.opt("focused") == true,
            marks = marks,
            href = body.opt("href") as? String,
            block = (body.opt("block") as? String)?.ifEmpty { "other" } ?: "other",
            canIndent = body.opt("canIndent") == true,
            canOutdent = body.opt("canOutdent") == true,
            canUndo = body.opt("canUndo") == true,
            canRedo = body.opt("canRedo") == true,
        )
    }

    internal fun handleScroll(body: JSONObject) {
        if (released || body.opt("pageId") != pageId || openPage != pageId) return
        val top = (body.opt("top") as? Number)?.toDouble() ?: return
        if (!top.isFinite()) return
        val value = top.coerceAtLeast(0.0)
        if (reportedTop == value) return
        reportedTop = value
        lastScrollTop = value
        scroll.scrolled(value.toFloat())
        workspace.navigator.updateView(visitId, value.toFloat())
    }

    internal fun handleBlockDrag(body: JSONObject) {
        if (released || body.opt("pageId") != pageId || openPage != pageId || !startReady || loading || failure != null) {
            return
        }
        when (body.opt("phase") as? String) {
            "lift" -> if (!draggingBlock) {
                draggingBlock = true
                view?.feedback(Feedback.Lift)
            }
            "drop" -> if (draggingBlock) {
                draggingBlock = false
                view?.feedback(Feedback.Drop)
            }
            "cancel" -> draggingBlock = false
        }
    }

    internal fun handleLog(body: JSONObject) {
        // The message that failed also answers with its error, which its sender handles; this is only for diagnosis.
        if (body.opt("level") == "error") android.util.Log.w("Basa", body.optString("text"))
    }

    internal fun handleTitleDraft(body: JSONObject) {
        if (released || body.opt("pageId") != pageId || openPage != pageId) return
        val title = body.opt("title") as? String ?: return
        titleDraft = title
    }

    internal fun handleReady() {
        if (!readyReceived) readyReceived = true
    }

    internal fun handlePageRendered(body: JSONObject) {
        if (released) return
        val id = body.opt("pageId") as? String ?: return
        if (id == pageId && openPage == pageId) renderedPageId = id
    }

    internal fun handleMetrics(body: JSONObject) {
        val waiter = metricsWaiter ?: return
        val detail = body.optJSONObject("keystrokeDetail")
        metricsWaiter = null
        if (detail == null) {
            waiter.completeExceptionally(EditorException(appString(R.string.foundation_editor_malformed)))
        } else {
            waiter.complete(detail)
        }
    }

    internal fun handleState() {
        // Debug state is never logged or stored.
    }

    internal fun requestPageHtml(body: JSONObject, guard: ReplyGuard) {
        val id = (body.opt("pageId") as? String) ?: pageId
        val anchor = body.opt("anchor") as? String
        workspace.scope.launch {
            try {
                val html = workspace.perform { it.embedHtml(id, anchor) }
                guard.answer(JSONObject().put("html", html ?: JSONObject.NULL), null)
            } catch (error: CancellationException) {
                guard.answer(null, appString(R.string.foundation_editor_unavailable))
                throw error
            } catch (error: Throwable) {
                guard.answer(null, workspace.message(error))
            }
        }
    }

    internal fun requestBacklinks(body: JSONObject, guard: ReplyGuard) {
        val id = (body.opt("pageId") as? String) ?: pageId
        workspace.scope.launch {
            try {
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
                guard.answer(JSONObject().put("items", items), null)
            } catch (error: CancellationException) {
                guard.answer(null, appString(R.string.foundation_editor_unavailable))
                throw error
            } catch (error: Throwable) {
                guard.answer(null, workspace.message(error))
            }
        }
    }

    internal fun requestUnlinkedMentions(body: JSONObject, guard: ReplyGuard) {
        val id = (body.opt("pageId") as? String) ?: pageId
        workspace.scope.launch {
            try {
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
                guard.answer(JSONObject().put("items", items), null)
            } catch (error: CancellationException) {
                guard.answer(null, appString(R.string.foundation_editor_unavailable))
                throw error
            } catch (error: Throwable) {
                guard.answer(null, workspace.message(error))
            }
        }
    }

    internal fun requestPreferences(body: JSONObject, guard: ReplyGuard) {
        workspace.scope.launch {
            try {
                if (body.opt("operation") == "set") {
                    val patch = body.optJSONObject("patch")
                        ?: throw EditorException(appString(R.string.foundation_editor_malformed))
                    workspace.setEditorPreferences(patch)
                    guard.answer(JSONObject.NULL, null)
                } else {
                    guard.answer(workspace.editorPreferences(), null)
                }
            } catch (error: CancellationException) {
                guard.answer(null, appString(R.string.foundation_editor_unavailable))
                throw error
            } catch (error: Throwable) {
                guard.answer(null, workspace.message(error))
            }
        }
    }

    internal fun requestPropertyTypes(body: JSONObject, guard: ReplyGuard) {
        workspace.scope.launch {
            try {
                if (body.opt("operation") == "write") {
                    val types = body.optJSONObject("types")
                        ?: throw EditorException(appString(R.string.foundation_editor_malformed))
                    val map = LinkedHashMap<String, String>()
                    val keys = types.keys()
                    while (keys.hasNext()) {
                        val key = keys.next()
                        val value = types.opt(key) as? String
                            ?: throw EditorException(appString(R.string.foundation_editor_malformed))
                        map[key] = value
                    }
                    workspace.writePropertyTypes(map)
                    guard.answer(JSONObject.NULL, null)
                } else {
                    val result = JSONObject()
                    for ((key, value) in workspace.propertyTypes()) result.put(key, value)
                    guard.answer(result, null)
                }
            } catch (error: CancellationException) {
                guard.answer(null, appString(R.string.foundation_editor_unavailable))
                throw error
            } catch (error: Throwable) {
                guard.answer(null, workspace.message(error))
            }
        }
    }

    internal fun requestApplyStarter(body: JSONObject, guard: ReplyGuard) {
        val id = body.opt("pageId") as? String
        val starter = body.opt("starter") as? String
        if (id == null || id != pageId || starter.isNullOrEmpty()) {
            guard.answer(JSONObject().put("ok", false).put("error", appString(R.string.foundation_editor_malformed)), null)
            return
        }
        workspace.scope.launch {
            try {
                val fields = dev.basa.android.library.starterFields(workspace.application, starter)
                workspace.fillPage(id, fields)
                guard.answer(JSONObject().put("ok", true), null)
            } catch (error: CancellationException) {
                guard.answer(JSONObject().put("ok", false).put("error", appString(R.string.foundation_editor_unavailable)), null)
                throw error
            } catch (error: Throwable) {
                guard.answer(JSONObject().put("ok", false).put("error", workspace.message(error)), null)
            }
        }
    }

    internal fun requestOpenExternal(href: String?) {
        val target = href?.takeIf { isExternalLink(it) }
        val opened = target != null && try {
            FileExchange.openLink(workspace.application, target)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            false
        }
        if (!opened) workspace.notice(appString(R.string.foundation_open_link_failed))
    }

    private fun isExternalLink(href: String): Boolean {
        val parsed = try {
            android.net.Uri.parse(href)
        } catch (_: Exception) {
            return false
        }
        val scheme = parsed.scheme?.lowercase(Locale.ROOT)
        return when (scheme) {
            "http", "https" -> !parsed.host.isNullOrBlank()
            "mailto" -> !parsed.schemeSpecificPart.isNullOrBlank()
            else -> false
        }
    }

    internal fun requestOpenPage(body: JSONObject) {
        val id = body.opt("pageId") as? String
        if (id.isNullOrEmpty()) return
        val find = nullableString(body, "find") ?: return
        val anchor = nullableString(body, "anchor") ?: return
        workspace.navigator.open(id, find.value, anchor.value)
    }

    private data class OptionalString(val value: String?)

    private fun nullableString(body: JSONObject, key: String): OptionalString? {
        if (!body.has(key) || body.isNull(key)) return OptionalString(null)
        val value = body.opt(key) as? String ?: return null
        return OptionalString(value)
    }

    internal fun requestOpenRunDiffs(body: JSONObject) {
        if (body.opt("pageId") != pageId || openPage != pageId) return
        val agent = body.opt("agent") as? String ?: return
        val start = (body.opt("start") as? Number)?.toDouble() ?: return
        val finish = (body.opt("finish") as? Number)?.toDouble() ?: return
        if (agent.isEmpty() || !start.isFinite() || !finish.isFinite() || start > finish) return
        val route = dev.basa.android.inbox.runRoute(agent, start, finish) ?: return
        workspace.navigator.go(Route.Run(route))
    }

    internal fun requestAskAgent(body: JSONObject) {
        val id = body.opt("pageId") as? String
        if (id == null || id != pageId || openPage != pageId) return
        val prompt = body.opt("prompt") as? String ?: return
        if (body.has("context") && !body.isNull("context") && body.opt("context") !is JSONObject) return
        val context = body.optJSONObject("context") ?: JSONObject()
        workspace.askAssistant(id, prompt, context)
    }

    internal fun requestBrowseTemplates(body: JSONObject) {
        val id = body.opt("pageId") as? String
        if (id == null || id != pageId || openPage != pageId) return
        workspace.navigator.show(dev.basa.android.shell.Sheet.Fill(id))
    }

    internal fun requestOpenToday(body: JSONObject) {
        val date = body.opt("date") as? String
        if (date.isNullOrEmpty()) return
        workspace.dailyNote(date)
    }

    internal fun requestOpenTag(body: JSONObject) {
        val tag = body.opt("tag") as? String
        if (tag.isNullOrEmpty()) return
        workspace.navigator.go(Route.Tag(tag))
    }

    internal fun requestFile(type: String, body: JSONObject, guard: ReplyGuard) {
        val accepted = setOf(
            "stageFile", "storeFiles", "getFile", "saveFile", "copyImage", "fetchImage", "fetchLinkPreview",
            "openVaultLink", "openHtmlFile", "fileExists", "pickFiles", "embedContent", "embedFolder",
        )
        if (type !in accepted) {
            guard.answer(null, appString(R.string.foundation_editor_unknown_message, type))
            return
        }
        val generation = viewGeneration
        workspace.scope.launch {
            try {
                val live = { !released && viewGeneration == generation && workspace.navigator.current.id == visitId }
                guard.answer(services.request(type, body, generation, live), null)
            } catch (error: CancellationException) {
                guard.answer(null, appString(R.string.foundation_editor_unavailable))
                throw error
            } catch (error: Throwable) {
                guard.answer(null, workspace.message(error))
            }
        }
    }

    override suspend fun getMetrics(): JSONObject {
        val appId = BuildConfig.APPLICATION_ID
        if (appId != "dev.basa.android.test" && appId != "dev.basa.android.test.benchmark") {
            throw EditorException(appString(R.string.foundation_editor_unavailable))
        }
        if (released) throw EditorException(appString(R.string.foundation_editor_unavailable))
        val waiter = CompletableDeferred<JSONObject>()
        withContext(Dispatchers.Main.immediate) {
            if (metricsWaiter != null) throw EditorException(appString(R.string.foundation_editor_not_ready))
            metricsWaiter = waiter
        }
        try {
            send(JSONObject().put("type", "getMetrics"))
            return withTimeout(10_000L) { waiter.await() }
        } catch (_: TimeoutCancellationException) {
            throw EditorException(appString(R.string.foundation_editor_timeout))
        } finally {
            withContext(Dispatchers.Main.immediate) {
                if (metricsWaiter === waiter) metricsWaiter = null
            }
        }
    }

}
