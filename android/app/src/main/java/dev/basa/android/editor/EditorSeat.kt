package dev.basa.android.editor

import dev.basa.android.app.Workspace
import dev.basa.android.shell.Visit

/** Owns one page visit's host, web view and resource services until the screen leaves it. */
internal class EditorSeat(
    val workspace: Workspace,
    val visit: Visit,
    val services: EditorServices,
) {
    val host = EditorHost(workspace, visit, services)
    private var view: EditorWebView? = null

    fun attachView(next: EditorWebView) {
        view = next
        host.mount(next)
    }

    fun release() {
        host.release()
        view = null
        services.reset()
    }
}
