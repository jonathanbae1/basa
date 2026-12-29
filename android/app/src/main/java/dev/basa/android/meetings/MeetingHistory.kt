package dev.basa.android.meetings

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.app.Workspace
import java.time.DateTimeException
import java.time.LocalDateTime
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import uniffi.basa_ffi.FfiMeetingPage
import uniffi.basa_ffi.FfiSnippet
import org.json.JSONTokener
import uniffi.basa_ffi.VaultHandle

data class MeetingNote(
    val id: String,
    val title: String,
    val dateMs: Long,
    /** The date carries a time: the title or the page's start stamp said so. */
    val hasTime: Boolean,
    val minutes: Int,
    val preview: String,
    val openActions: Int,
)

private val TITLE_STAMP = Regex("""(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})""")

/** The time a new meeting's title carries, in local time. */
internal fun stampInTitle(title: String, zone: ZoneId = ZoneId.systemDefault()): Long? {
    val match = TITLE_STAMP.find(title) ?: return null
    val parts = (1..5).map { match.groupValues[it].toIntOrNull() ?: return null }
    return try {
        LocalDateTime.of(parts[0], parts[1], parts[2], parts[3], parts[4])
            .atZone(zone).toInstant().toEpochMilli()
    } catch (_: DateTimeException) {
        null
    }
}

internal data class HistoryKnown(val revision: String?, val note: MeetingNote?)
internal data class HistoryScan(val notes: List<MeetingNote>, val known: Map<String, HistoryKnown>, val unreadable: Int)

/** The meetings among the vault's pages, wherever they were recorded. */
class MeetingHistory {
    var notes by mutableStateOf<List<MeetingNote>>(emptyList())
        private set
    var loaded by mutableStateOf(false)
        private set
    /** Pages that may be meetings but could not be read. */
    var unreadable by mutableStateOf(0)
        private set
    var failure by mutableStateOf<String?>(null)
        private set
    private var known: Map<String, HistoryKnown> = emptyMap()

    suspend fun refresh(workspace: Workspace) {
        val snapshot = known
        val scan = try {
            workspace.perform { vault -> scanMeetings(vault, snapshot) }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            failure = workspace.message(error)
            return
        }
        known = scan.known
        if (notes != scan.notes) notes = scan.notes
        unreadable = scan.unreadable
        failure = null
        loaded = true
    }

    suspend fun find(workspace: Workspace, term: String): Map<String, FfiSnippet?> {
        val found = workspace.perform { vault -> vault.search(term, 5_000u) }
        val result = LinkedHashMap<String, FfiSnippet?>()
        for (hit in found) {
            if (!result.containsKey(hit.pageId)) result[hit.pageId] = hit.snippet
        }
        return result
    }

    internal fun reset() {
        known = emptyMap()
        notes = emptyList()
        loaded = false
        unreadable = 0
        failure = null
    }
}

suspend fun refresh(workspace: Workspace) = workspace.meetings.history.refresh(workspace)

suspend fun find(workspace: Workspace, term: String): Map<String, FfiSnippet?> =
    workspace.meetings.history.find(workspace, term)

/** Only reads changed pages whose indexed content includes a transcript. */
internal fun scanMeetings(vault: VaultHandle, known: Map<String, HistoryKnown>): HistoryScan {
    val nextKnown = HashMap<String, HistoryKnown>()
    val notes = mutableListOf<MeetingNote>()
    var unreadable = 0
    for (page in vault.meetingPages()) {
        val old = known[page.id]
        if (old != null && page.revision != null && old.revision == page.revision &&
            (old.note?.title ?: page.title) == page.title
        ) {
            nextKnown[page.id] = old
            old.note?.let { notes += it }
            continue
        }
        try {
            val docJson = vault.readPage(page.id).docJson
            val parsed = JSONTokener(docJson).nextValue()
            if (parsed !is org.json.JSONObject) throw IllegalArgumentException("Meeting document is not an object.")
            val content = parseMeeting(docJson)
            val note = content?.let { meetingNote(page, it) }
            nextKnown[page.id] = HistoryKnown(page.revision, note)
            if (note != null) notes += note
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            nextKnown[page.id] = HistoryKnown(page.revision, null)
            unreadable += 1
        }
    }
    notes.sortByDescending { it.dateMs }
    return HistoryScan(notes, nextKnown, unreadable)
}

private fun meetingNote(page: FfiMeetingPage, content: MeetingContent): MeetingNote {
    val stamp = page.startedMs ?: stampInTitle(page.title)
    return MeetingNote(
        id = page.id,
        title = page.title,
        dateMs = stamp ?: page.createdMs,
        hasTime = stamp != null,
        minutes = content.minutes,
        preview = content.preview,
        openActions = content.openActions,
    )
}
