package dev.basa.android.editor

import dev.basa.android.app.EditorPort
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Visit
import dev.basa.android.ui.ScrollChrome
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.basa_ffi.FfiChangeEvent

/** Owns one page visit's host, web view and resource services until the screen leaves it and no hold remains. */
internal class EditorSeat(
    val workspace: Workspace,
    val visit: Visit,
    val services: EditorServices,
) : EditorPort {
    val host = EditorHost(workspace, visit, services)
    override val visitId: String get() = host.visitId
    override val pageId: String get() = host.pageId
    override val scroll: ScrollChrome get() = host.scroll
    private var view: EditorWebView? = null
    private val destroyed = java.util.Collections.newSetFromMap(java.util.WeakHashMap<EditorWebView, Boolean>())
    private val gate = ReleaseGate()
    private var releaseRequested = false
    private var flushInProgress: CompletableDeferred<Unit>? = null

    private fun destroyOnce(target: EditorWebView) {
        if (destroyed.add(target)) target.destroy()
    }

    fun attachView(next: EditorWebView) {
        if (releaseRequested) {
            destroyOnce(next)
            return
        }
        view = next
        host.mount(next)
    }

    private inner class Hold {
        private val released = AtomicBoolean(false)

        fun release() {
            if (!released.compareAndSet(false, true)) return
            releaseHold()
        }
    }

    private fun retain(): Hold? {
        if (!gate.hold()) return null
        return Hold()
    }

    private fun releaseHold() {
        if (gate.releaseHold()) finish()
    }

    override fun release() {
        releaseRequested = true
        if (gate.release()) finish()
    }

    fun releaseView(target: EditorWebView) {
        if (view === target) {
            releaseRequested = true
            if (gate.release()) finish()
        } else {
            destroyOnce(target)
        }
    }

    private fun finish() {
        val target = view
        view = null
        workspace.detachEditor(this)
        host.release()
        services.close()
        if (target != null) destroyOnce(target)
    }

    override suspend fun flush() {
        var join: CompletableDeferred<Unit>? = null
        var release: (() -> Unit)? = null
        var operation: CompletableDeferred<Unit>? = null
        var page = ""
        withContext(Dispatchers.Main.immediate) {
            val current = flushInProgress
            if (current != null) {
                join = current
                return@withContext
            }
            val hold = gate.hold()
            if (!hold) return@withContext
            val done = CompletableDeferred<Unit>()
            flushInProgress = done
            operation = done
            release = { if (gate.releaseHold()) finish() }
            page = pageId
            workspace.beginPageFlush(host, page)
        }
        val waiting = join
        if (waiting != null) {
            waiting.await()
            return
        }
        val done = operation
        val finishHold = release
        if (done == null || finishHold == null) {
            host.flush()
            return
        }
        var failure: Throwable? = null
        try {
            host.flush()
        } catch (error: CancellationException) {
            failure = error
            throw error
        } catch (error: Throwable) {
            failure = error
            throw error
        } finally {
            withContext(NonCancellable + Dispatchers.Main.immediate) {
                workspace.endPageFlush(host, page)
                if (flushInProgress === done) flushInProgress = null
                finishHold()
                if (failure == null) done.complete(Unit) else done.completeExceptionally(failure)
            }
        }
    }

    override suspend fun selectedText(): String? = host.selectedText()
    override suspend fun insertMarkdown(markdown: String): Boolean = host.insertMarkdown(markdown)
    override suspend fun fill(fields: JSONObject) = host.fill(fields)
    override suspend fun print(title: String) = host.print(title)
    override fun scrollToTop() = host.scrollToTop()
    override fun revealTask(index: UInt) = host.revealTask(index)
    override fun changed(event: FfiChangeEvent) = host.changed(event)
    override fun reconcile() = host.reconcile()
    override fun updateAppearance() = host.updateAppearance()
}
