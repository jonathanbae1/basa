package dev.basa.android.meetings

import java.util.UUID
import kotlinx.coroutines.CancellationException
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.FfiPageNode
import uniffi.basa_ffi.FfiPageRead
import uniffi.basa_ffi.VaultException
import uniffi.basa_ffi.VaultHandle

/** Where a saved meeting note ended up. `chosenGone` is true when the chosen folder was unusable and the note went to the top level. */
data class SavedNote(val id: String, var parent: String?, var chosenGone: Boolean)

/** A save that stopped on purpose while keeping the draft, so the person can resolve it. */
sealed class MeetingSaveException(message: String) : Exception(message) {
    class NoteInTrash(val pageId: String) : MeetingSaveException("The meeting note is in the Trash.")
    class NeedsResolution(val pageId: String, val parentId: String?) : MeetingSaveException("A page with this meeting's id exists but doesn't match the draft.")
}

internal fun FfiPageNode.takesMovedPages(): Boolean =
    kind != FfiPageKind.CANVAS && kind != FfiPageKind.DATABASE

private val SECTION_KEYS = listOf(
    "Summary" to "",
    "Decisions" to "- ",
    "Actions" to "- [ ] ",
    "Open questions" to "- ",
)

private val SPACES = Regex("[\\s\\p{Z}\\u0085\\u2028\\u2029]+")
private val MARKUP = Regex(
    """[\\*_`<\[\]$]|&(?=#?[\p{L}\p{N}\p{M}_]+;)|~(?=~)|(?<=~)~|=(?==)|(?<==)=|#(?=[\p{L}\p{N}\p{M}_])|^[-+>#|:^]""",
)
private val LEADING_NUMBER = Regex("""^(\d+)([.)])""")

/** Speech is text, never markup: a spoken or generated character must not become a tag, link or list. */
internal fun escapeMeetingText(text: String): String {
    val collapsed = SPACES.replace(text.replace("\u0000", ""), " ")
    val escaped = MARKUP.replace(collapsed) { "\\" + it.value }
    return LEADING_NUMBER.replace(escaped) { it.groupValues[1] + "\\" + it.groupValues[2] }
}

/** The page text of a meeting draft, in the shared wire format. */
fun markdown(draft: Draft): String {
    val blocks = mutableListOf<String>()
    val lines = draft.lines.orEmpty()
    val available = mutableSetOf<Source>()
    val transcriptBlocks = mutableListOf<String>()
    if (!lines.isEmpty()) {
        for ((index, line) in lines.withIndex()) {
            val source = source(index, line)
            transcriptBlocks += "**${source.clock}** ${escapeMeetingText(line.text)} ^${source.blockId}"
            if (draft.digest?.provenance != null && !draft.stale) available.add(source)
        }
    }

    val digest = draft.digest
    if (digest != null) {
        fun append(section: String, text: String, mark: String) {
            val rows = text.split('\n').map { it.trim() }.filter { it.isNotEmpty() }
            if (rows.isEmpty()) return
            blocks += "## $section"
            val points = digest.provenance[section].orEmpty()
            val seen = mutableSetOf<String>()
            val duplicates = mutableSetOf<String>()
            for (row in rows) if (!seen.add(row)) duplicates.add(row)
            val items = rows.map { row ->
                var item = mark + escapeMeetingText(row)
                val sources = points[row]
                if (!duplicates.contains(row) && sources != null) {
                    for (source in sources) {
                        if (available.contains(source)) {
                            item += " [${source.clock}](basa://page/${draft.id}#%5E${source.blockId})"
                        }
                    }
                    if (!sources.all { available.contains(it) }) item += " Source unavailable"
                }
                item
            }
            blocks += items.joinToString(if (mark.isEmpty()) "\n\n" else "\n")
        }
        for ((section, mark) in SECTION_KEYS) {
            val text = when (section) {
                "Summary" -> digest.summary
                "Decisions" -> digest.decisions
                "Actions" -> digest.actions
                else -> digest.questions
            }
            append(section, text, mark)
        }
    }
    if (transcriptBlocks.isNotEmpty()) {
        blocks += "<details>\n<summary>Transcript</summary>"
        blocks += transcriptBlocks
        blocks += "</details>"
    }
    return "---\nicon: \"📝\"\nmeetingStartedMs: ${draft.startedMs}\n---\n" + blocks.joinToString("\n\n") + "\n"
}

/**
 * Writes the draft as a page, or recognises the note a previous interrupted save already wrote.
 * The draft's id is the page id, so a retried save never creates a second page.
 */
fun saveMeeting(vault: VaultHandle, draft: Draft, parentId: String?): SavedNote {
    val pages = vault.pageTree()
    val trashed = trashIds(vault)
    val existing = try {
        vault.readPage(draft.id)
    } catch (error: VaultException.PageNotFound) {
        null
    }
    if (existing != null || draft.id in trashed) {
        val live = pages.firstOrNull { it.id == draft.id }
        if (existing == null || live == null) throw MeetingSaveException.NoteInTrash(draft.id)
        if (!matchesDraft(existing, draft)) throw MeetingSaveException.NeedsResolution(draft.id, live.parentId)
        val chosenGone = parentId != null && pages.none { it.id == parentId && it.takesMovedPages() }
        return SavedNote(draft.id, live.parentId, chosenGone)
    }

    val chosen = parentId?.takeIf { id -> pages.any { it.id == id && it.takesMovedPages() } }
    val chosenGone = parentId != null && chosen == null
    val commandId = UUID.randomUUID().toString()
    val command = JSONObject()
        .put("type", "page.createFromFolder")
        .put("id", draft.id)
        .put("parentId", chosen ?: JSONObject.NULL)
        .put("title", pageTitle(draft.title))
        .put("literal", true)
        .put("files", JSONArray().put(JSONObject().put("path", "Meeting.md").put("text", markdown(draft))))
        .put("now", System.currentTimeMillis())
    val request = JSONObject()
        .put("type", "execute")
        .put("commandId", commandId)
        .put("bases", JSONObject())
        .put("commands", JSONArray().put(command))
    val reply = executeRequest(vault, request.toString())
    if (reply.optString("type") != "commandResult" || reply.optString("commandId") != commandId) {
        throw VaultException.Internal("Unexpected response from the workspace.")
    }
    if (reply.opt("ok") != true) {
        throw VaultException.WriteRefused(reply.optString("error").ifEmpty { "The workspace refused the change." })
    }

    val live = vault.pageTree().firstOrNull { it.id == draft.id }
        ?: throw VaultException.Internal("The saved meeting note is not in the workspace tree.")
    val written = vault.readPage(draft.id)
    if (written.pageId != draft.id || !matchesDraft(written, draft)) {
        throw VaultException.Internal("The saved meeting note could not be read back.")
    }
    return SavedNote(draft.id, live.parentId, chosenGone)
}

private fun trashIds(vault: VaultHandle): Set<String> = vault.trash().map { it.id }.toSet()

private fun executeRequest(vault: VaultHandle, requestJson: String): JSONObject {
    val raw = vault.execute(requestJson)
    return try {
        JSONTokener(raw).nextValue() as? JSONObject
    } catch (_: Exception) {
        null
    } ?: throw VaultException.Internal("Unexpected response from the workspace.")
}

/** The title the vault stores: trimmed, with every run of white space as one space. A page needs one, so blank has a name. */
internal fun pageTitle(title: String): String =
    title.trim().split(' ', '\t', '\n', '\r').filter { it.isNotEmpty() }.joinToString(" ").ifEmpty { "Meeting" }

/** Whether a page read back from the vault holds the complete meeting note this draft describes. */
internal fun matchesDraft(read: FfiPageRead, draft: Draft): Boolean {
    if (read.pageId != draft.id) return false
    if (read.title != pageTitle(draft.title)) return false
    val content = parseMeetingDocument(read.docJson) ?: return false
    val lines = draft.lines.orEmpty()
    if (content.transcript.size != lines.size) return false
    if (content.turns.size != lines.size) return false
    val transcriptMatches = lines.withIndex().all { (index, line) ->
        val turn = content.transcript[index]
        val expected = SPACES.replace(line.text.replace("\u0000", ""), " ").trim()
        val expectedId = source(index, line).blockId
        turn.clock == meetingClock(line.startFrame) &&
            turn.text == expected &&
            content.turns[index].id == expectedId
    }
    if (!transcriptMatches) return false
    return sameSections(content.sections, expectedSections(draft, lines))
}

private fun expectedSections(draft: Draft, lines: List<Line>): List<MeetingContent.Section> {
    val digest = draft.digest ?: return emptyList()
    val available = mutableSetOf<Source>()
    if (!draft.stale) {
        for ((index, line) in lines.withIndex()) available.add(source(index, line))
    }
    val sections = mutableListOf<MeetingContent.Section>()
    for ((section, mark) in SECTION_KEYS) {
        val text = when (section) {
            "Summary" -> digest.summary
            "Decisions" -> digest.decisions
            "Actions" -> digest.actions
            else -> digest.questions
        }
        val rows = text.split('\n').map { it.trim() }.filter { it.isNotEmpty() }
        if (rows.isEmpty()) continue
        val points = digest.provenance[section].orEmpty()
        val seen = mutableSetOf<String>()
        val duplicates = mutableSetOf<String>()
        for (row in rows) if (!seen.add(row)) duplicates.add(row)
        val items = rows.map { row ->
            val base = SPACES.replace(row.replace("\u0000", ""), " ").trim()
            val sources = if (duplicates.contains(row)) null else points[row]
            val links = mutableListOf<MeetingContent.Source>()
            var unavailable = false
            if (sources != null) {
                for (point in sources) {
                    if (available.contains(point)) {
                        links += MeetingContent.Source(point.clock, "basa://page/${draft.id}#%5E${point.blockId}")
                    } else {
                        unavailable = true
                    }
                }
            }
            MeetingContent.Item(
                text = if (unavailable) "$base Source unavailable" else base,
                done = if (mark.startsWith("- [ ]")) false else null,
                sources = links,
            )
        }
        sections += MeetingContent.Section(section, items)
    }
    return sections
}

private fun sameSections(actual: List<MeetingContent.Section>, expected: List<MeetingContent.Section>): Boolean {
    if (actual.size != expected.size) return false
    return actual.zip(expected).all { (seen, wanted) ->
        seen.title == wanted.title &&
            seen.items.size == wanted.items.size &&
            seen.items.zip(wanted.items).all { (left, right) ->
                normalized(left.text) == normalized(right.text) &&
                    left.done == right.done &&
                    sameSources(left.sources, right.sources)
            }
    }
}

private fun normalized(text: String): String =
    SPACES.replace(text.replace("\u0000", ""), " ").trim()

private fun sameSources(actual: List<MeetingContent.Source>, expected: List<MeetingContent.Source>): Boolean {
    if (actual.size != expected.size) return false
    return actual.zip(expected).all { (left, right) ->
        left.clock == right.clock &&
            left.href.replace("%5e", "%5E", ignoreCase = true) ==
            right.href.replace("%5e", "%5E", ignoreCase = true)
    }
}
