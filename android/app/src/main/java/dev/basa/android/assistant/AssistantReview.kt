package dev.basa.android.assistant

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.app.Workspace
import dev.basa.android.inbox.markInbox
import dev.basa.android.ui.Feedback
import kotlinx.coroutines.CancellationException
import uniffi.basa_ffi.FfiAssistantEdit
import uniffi.basa_ffi.FfiAssistantEditState
import uniffi.basa_ffi.FfiInboxState
import uniffi.basa_ffi.FfiReviewId

enum class ReviewAction { ACCEPT, UNDO, DISMISS, MARK_SEEN }

fun FfiAssistantEdit.needsReview(): Boolean =
    state == FfiAssistantEditState.PROPOSED || (state == FfiAssistantEditState.APPLIED && !seen)

class AssistantReview internal constructor(
    private val workspace: Workspace,
    private val onEditForgotten: suspend (String) -> Unit = { id -> workspace.assistant.forgetEdit(id) },
) {
    var items: List<FfiAssistantEdit> by mutableStateOf(emptyList())
        private set
    var failure: AssistantFailure? by mutableStateOf(null)
        private set
    var loading: Boolean by mutableStateOf(false)
        private set
    var busy: Boolean by mutableStateOf(false)
        private set

    private val gate = Any()
    private val generations = HashMap<String?, Int>()
    private var lastPageId: String? = null

    private fun nextGeneration(key: String?): Int = synchronized(gate) {
        val next = (generations[key] ?: 0) + 1
        generations[key] = next
        next
    }

    private fun currentGeneration(key: String?): Int = synchronized(gate) { generations[key] ?: 0 }

    suspend fun load(pageId: String? = null): List<FfiAssistantEdit> {
        val generation = nextGeneration(pageId)
        loading = true
        try {
            val feed = workspace.reviewFeed.mapNotNull { row -> row.action?.let { it.editId to row.mark } }.toMap()
            val latest = workspace.perform { vault -> vault.assistantEdits(pageId) }.mapNotNull { edit ->
                when (feed[edit.id]) {
                    FfiInboxState.CLEARED -> null
                    FfiInboxState.READ -> if (edit.seen) edit else edit.copy(seen = true)
                    FfiInboxState.UNREAD -> if (!edit.seen) edit else edit.copy(seen = false)
                    null -> edit
                }
            }
            if (generation != currentGeneration(pageId)) return latest
            lastPageId = pageId
            if (pageId == null) items = latest
            failure = null
            return latest
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            if (generation == currentGeneration(pageId)) {
                lastPageId = pageId
                failure = error.toAssistantFailure()
            }
            return emptyList()
        } finally {
            if (generation == currentGeneration(pageId)) loading = false
        }
    }

    fun update(edit: FfiAssistantEdit) {
        val index = items.indexOfFirst { it.id == edit.id }
        if (index >= 0) {
            items = items.toMutableList().also { it[index] = edit }
        } else {
            items = listOf(edit) + items
        }
    }

    internal fun removeItem(id: String) {
        items = items.filterNot { it.id == id }
    }

    private fun remove(id: String) {
        removeItem(id)
    }

    suspend fun act(edit: FfiAssistantEdit, action: ReviewAction): FfiAssistantEdit? {
        if (busy) return null
        busy = true
        try {
            val result = try {
                when (action) {
                    ReviewAction.ACCEPT -> {
                        workspace.flushEditor()
                        workspace.perform { vault -> vault.assistantAcceptReviewed(edit.id, edit.diff) }
                    }
                    ReviewAction.UNDO -> {
                        workspace.flushEditor()
                        workspace.perform { vault -> vault.assistantUndo(edit.id) }
                    }
                    ReviewAction.DISMISS -> {
                        workspace.perform { vault -> vault.assistantDismiss(edit.id) }
                        null
                    }
                    ReviewAction.MARK_SEEN -> {
                        markInbox(workspace, listOf(FfiReviewId.AssistantAction(edit.id)), FfiInboxState.READ)
                        edit.copy(seen = true)
                    }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                val failure = error.toAssistantFailure()
                try {
                    load(lastPageId)
                } catch (reloadError: CancellationException) {
                    throw reloadError
                } catch (_: Throwable) {
                    // The original failure is the one worth showing.
                }
                workspace.reloadInbox()
                this.failure = failure
                return null
            }

            if (action == ReviewAction.DISMISS) {
                workspace.reloadInbox()
                remove(edit.id)
                if (workspace.assistant.review !== this) workspace.assistant.review.removeItem(edit.id)
                if (edit.state == FfiAssistantEditState.PROPOSED) {
                    try {
                        onEditForgotten(edit.id)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                }
            } else if (result != null) {
                update(result)
                if (workspace.assistant.review !== this) workspace.assistant.review.update(result)
            }
            failure = null

            if (action == ReviewAction.ACCEPT || action == ReviewAction.UNDO) {
                try {
                    workspace.settle()
                    workspace.reminders.settle()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
                workspace.application.emitFeedback(Feedback.Success)
            }
            return result
        } finally {
            busy = false
        }
    }
}
