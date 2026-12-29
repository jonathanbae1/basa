package dev.basa.android.editor

import org.json.JSONObject

/** Routes one validated editor message from the main frame to its handler. */
internal class EditorBridge(private val host: EditorHost) {
    fun dispatch(message: JSONObject, guard: EditorHost.ReplyGuard) {
        when (val type = message.opt("type") as? String) {
            null -> guard.answer(null, host.appString(dev.basa.android.R.string.foundation_editor_malformed))
            "write" -> {
                host.enqueueWrite(message)
                guard.answer(null, null)
            }
            "execute" -> {
                host.enqueueExecute(message)
                guard.answer(null, null)
            }
            "resync" -> {
                val page = message.opt("pageId") as? String
                if (page != null) host.enqueueResync(page)
                guard.answer(null, null)
            }
            "scroll" -> {
                host.handleScroll(message)
                guard.answer(null, null)
            }
            "blockDrag" -> {
                host.handleBlockDrag(message)
                guard.answer(null, null)
            }
            "formatState" -> {
                host.handleFormatState(message)
                guard.answer(null, null)
            }
            "log" -> {
                host.handleLog(message)
                guard.answer(null, null)
            }
            "ready" -> {
                host.handleReady()
                guard.answer(null, null)
            }
            "pageRendered" -> {
                host.handlePageRendered(message)
                guard.answer(null, null)
            }
            "metrics" -> {
                host.handleMetrics(message)
                guard.answer(null, null)
            }
            "state" -> {
                host.handleState()
                guard.answer(null, null)
            }
            "titleDraft" -> {
                host.handleTitleDraft(message)
                guard.answer(null, null)
            }
            "pageDrag" -> guard.answer(null, null)
            "dialog" -> host.requestDialog(message, guard)
            "toast" -> host.requestToast(message, guard)
            "conflictState" -> host.requestConflictState(message, guard)
            "openPage" -> {
                host.requestOpenPage(message)
                guard.answer(null, null)
            }
            "openTag" -> {
                host.requestOpenTag(message)
                guard.answer(null, null)
            }
            "openToday" -> {
                host.requestOpenToday(message)
                guard.answer(null, null)
            }
            "openRunDiffs" -> {
                host.requestOpenRunDiffs(message)
                guard.answer(null, null)
            }
            "openLink" -> {
                host.requestOpenExternal(message.opt("href") as? String)
                guard.answer(null, null)
            }
            "askAgent" -> {
                host.requestAskAgent(message)
                guard.answer(null, null)
            }
            "browseTemplates" -> {
                host.requestBrowseTemplates(message)
                guard.answer(null, null)
            }
            "importDone" -> {
                host.importDone(message)
                guard.answer(null, null)
            }
            "embedFrame" -> {
                host.services.positionPlayer(message)
                guard.answer(null, null)
            }
            "pageHtml" -> host.requestPageHtml(message, guard)
            "backlinks" -> host.requestBacklinks(message, guard)
            "unlinkedMentions" -> host.requestUnlinkedMentions(message, guard)
            "preferences" -> host.requestPreferences(message, guard)
            "propertyTypes" -> host.requestPropertyTypes(message, guard)
            "applyStarter" -> host.requestApplyStarter(message, guard)
            else -> host.requestFile(type, message, guard)
        }
    }
}
