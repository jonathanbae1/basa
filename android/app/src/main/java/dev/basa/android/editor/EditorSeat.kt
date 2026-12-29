package dev.basa.android.editor

import dev.basa.android.app.EditorPort
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Visit
import dev.basa.android.ui.ScrollChrome
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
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
        var waiting: CompletableDeferred<Unit>? = null
        withContext(Dispatchers.Main.immediate) {
            val current = flushInProgress
            if (current != null) {
                waiting = current
                return@withContext
            }
            if (!gate.hold()) {
                val failed = CompletableDeferred<Unit>()
                failed.completeExceptionally(
                    IllegalStateException(
                        workspace.application.getString(dev.basa.android.R.string.foundation_workspace_unavailable),
                    ),
                )
                waiting = failed
                return@withContext
            }
            val done = CompletableDeferred<Unit>()
            flushInProgress = done
            waiting = done
            val page = pageId
            workspace.beginPageFlush(host, page)
            workspace.application.processScope.launch(start = CoroutineStart.UNDISPATCHED) {
                var failure: Throwable? = null
                try {
                    if (!workspace.enterEditorWrite()) {
                        throw IllegalStateException(
                            workspace.application.getString(dev.basa.android.R.string.foundation_workspace_unavailable),
                        )
                    }
                    try {
                        host.flush()
                    } finally {
                        workspace.leaveEditorWrite()
                    }
                } catch (error: CancellationException) {
                    failure = error
                    throw error
                } catch (error: Throwable) {
                    failure = error
                } finally {
                    withContext(NonCancellable + Dispatchers.Main.immediate) {
                        workspace.endPageFlush(host, page)
                        if (flushInProgress === done) flushInProgress = null
                        if (gate.releaseHold()) finish()
                        if (failure == null) done.complete(Unit) else done.completeExceptionally(failure)
                    }
                }
            }
        }
        waiting?.await()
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
