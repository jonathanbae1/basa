package dev.basa.android.meetings

import java.text.BreakIterator
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.basa_ffi.VaultHandle

/** The ways a transcript turn edit can be refused; the UI turns each into its own message. */
sealed class MeetingEditException : Exception() {
    class Changed : MeetingEditException()
    class Unsupported : MeetingEditException()
    class ReadOnly : MeetingEditException()
    class Merged : MeetingEditException()
    class InvalidName : MeetingEditException()
    class Refused(val detail: String?) : MeetingEditException()
}

sealed interface Change {
    data class Rename(val name: String, val all: Boolean) : Change
    data class Split(val after: Int) : Change
    data object MergeNext : Change
}

/** What an applied transcript edit replaced, so the same write can be undone once at that revision. */
class Undo internal constructor(val revision: String, internal val blocks: Map<Int, JSONObject>)

/** A turn being edited, tied to the revision it was read at and its unfiltered transcript index. */
data class TurnDraft(val id: Int, val revision: String, val content: MeetingContent)

/** Edits saved turns using the page editor's top-level block protocol, not a Markdown rebuild. */
fun correct(vault: VaultHandle, id: String, revision: String, index: Int, change: Change): Undo =
    write(vault, id, revision) { doc, blocks ->
        val content = parseMeeting(doc.toString()) ?: throw MeetingEditException.Changed()
        if (index !in content.turns.indices) throw MeetingEditException.Changed()
        edited(blocks, content, index, change)
    }

fun undo(vault: VaultHandle, id: String, undo: Undo) {
    write(vault, id, undo.revision) { _, _ -> undo.blocks.mapValues { (_, node) -> copyObject(node) } }
}

private fun write(
    vault: VaultHandle,
    pageId: String,
    revision: String,
    edit: (JSONObject, List<JSONObject>) -> Map<Int, JSONObject>,
): Undo {
    val session = vault.openPage(pageId)
    try {
        val page = parseObject(session.load()) ?: throw MeetingEditException.Changed()
        if (page.optString("revision") != revision || page.optString("pageId") != pageId) {
            throw MeetingEditException.Changed()
        }
        if (!page.has("generation") || page.isNull("generation")) throw MeetingEditException.Changed()
        val generation = page.optInt("generation", Int.MIN_VALUE)
        if (generation == Int.MIN_VALUE) throw MeetingEditException.Changed()
        val doc = page.optJSONObject("doc") ?: throw MeetingEditException.Changed()
        val content = doc.optJSONArray("content") as? JSONArray ?: throw MeetingEditException.Changed()
        val blocks = content.objects()
        if (page.opt("readOnly") != false) throw MeetingEditException.ReadOnly()

        val updates = edit(doc, blocks)
        val originals = HashMap<Int, JSONObject>()
        val replacements = JSONArray()
        for ((offset, node) in updates) {
            if (offset !in blocks.indices) throw MeetingEditException.Changed()
            originals[offset] = copyObject(blocks[offset])
            replacements.put(JSONObject().put("id", "b$generation-$offset").put("node", node))
        }
        val request = UUID.randomUUID().toString()
        val message = JSONObject()
            .put("type", "write")
            .put("pageId", pageId)
            .put("requestId", request)
            .put("baseRevision", revision)
            .put("blocks", replacements)
        if (session.externalChange() != null) throw MeetingEditException.Changed()
        val reply = session.write(message.toString()).firstOrNull()
        val ack = reply?.let(::parseObject) ?: throw MeetingEditException.Changed()
        if (ack.optString("type") != "ack" || ack.optString("requestId") != request) {
            throw MeetingEditException.Changed()
        }
        when (ack.optString("outcome")) {
            "applied" -> Unit
            "merged" -> throw MeetingEditException.Merged()
            "conflict" -> throw MeetingEditException.Changed()
            else -> throw MeetingEditException.Refused(
                if (ack.has("error") && !ack.isNull("error")) ack.optString("error") else null,
            )
        }
        if (!ack.has("revision") || ack.isNull("revision")) throw MeetingEditException.Refused(null)
        val saved = ack.optString("revision")
        if (saved.isEmpty()) throw MeetingEditException.Refused(null)
        return Undo(saved, originals)
    } finally {
        session.close()
    }
}

internal fun edited(
    blocks: List<JSONObject>,
    content: MeetingContent,
    index: Int,
    change: Change,
): Map<Int, JSONObject> {
    val selected = content.transcript.getOrNull(index) ?: throw MeetingEditException.Changed()
    if (index !in content.turns.indices) throw MeetingEditException.Changed()
    val rows = when (change) {
        is Change.Rename -> if (change.all) {
            content.transcript.indices.filter { content.transcript[it].speaker == selected.speaker }
        } else {
            listOf(index)
        }
        else -> listOf(index)
    }

    val result = HashMap<Int, JSONObject>()
    val byBlock = LinkedHashMap<Int, MutableList<Int>>()
    for (row in rows) byBlock.getOrPut(content.turns[row].block) { mutableListOf() }.add(row)
    for ((blockOffset, matches) in byBlock) {
        val original = blocks.getOrNull(blockOffset) ?: throw MeetingEditException.Changed()
        val details = copyObject(original)
        val children = details.optJSONArray("content") ?: throw MeetingEditException.Changed()
        val byBody = LinkedHashMap<Int, MutableList<Int>>()
        for (row in matches) byBody.getOrPut(content.turns[row].body) { mutableListOf() }.add(row)
        for ((bodyOffset, bodyRows) in byBody) {
            val body = children.optJSONObject(bodyOffset) ?: throw MeetingEditException.Changed()
            var paragraphs = body.optJSONArray("content") ?: throw MeetingEditException.Changed()
            for (row in bodyRows) {
                val turn = content.turns.getOrNull(row) ?: throw MeetingEditException.Changed()
                val paragraph = paragraphs.optJSONObject(turn.paragraph) ?: throw MeetingEditException.Changed()
                val nodes = copyArray(paragraph.optJSONArray("content") ?: throw MeetingEditException.Changed())
                when (change) {
                    is Change.Rename -> {
                        val name = change.name.trim()
                        if (name.contains('\n') || name.contains('\r')) throw MeetingEditException.InvalidName()
                        val bold = nodes.optJSONObject(0) ?: throw MeetingEditException.Changed()
                        bold.put("text", content.transcript[row].clock + if (name.isEmpty()) "" else " $name")
                        paragraph.put("content", nodes)
                    }
                    is Change.Split -> {
                        val (left, right) = splitNodes(nodes, selected, change.after)
                        paragraph.put("content", left)
                        paragraphs = paragraphs.insertAt(
                            turn.paragraph + 1,
                            JSONObject().put("type", "paragraph").put("content", right),
                        )
                    }
                    Change.MergeNext -> {
                        if (!content.canMerge(row)) throw MeetingEditException.Changed()
                        val next = paragraphs.optJSONObject(turn.paragraph + 1)
                            ?: throw MeetingEditException.Changed()
                        val nextNodes = copyArray(
                            next.optJSONArray("content") ?: throw MeetingEditException.Changed(),
                        )
                        nextNodes.getJSONObject(0).put("text", content.transcript[row + 1].clock)
                        nodes.put(JSONObject().put("type", "text").put("text", " "))
                        for (i in 0 until nextNodes.length()) {
                            nodes.put(copyObject(nextNodes.getJSONObject(i)))
                        }
                        paragraphs = paragraphs.dropAt(turn.paragraph + 1)
                        paragraph.put("content", nodes)
                    }
                }
            }
            body.put("content", paragraphs)
        }
        details.put("content", children)
        result[blockOffset] = details
    }
    return result
}

/**
 * Splits one paragraph's inline nodes at grapheme offset `after` in the line text, keeping each
 * side's marks. The second half gets a leading space when needed and no block id.
 */
internal fun splitNodes(
    nodes: JSONArray,
    line: MeetingContent.Line,
    after: Int,
): Pair<JSONArray, JSONArray> {
    if (nodes.length() == 0) throw MeetingEditException.Unsupported()
    for (i in 1 until nodes.length()) {
        val node = nodes.optJSONObject(i) ?: throw MeetingEditException.Unsupported()
        if (node.optString("type") != "text") throw MeetingEditException.Unsupported()
    }
    val boundaries = graphemeBoundaries(line.text)
    if (after <= 0 || after >= boundaries.size - 1) throw MeetingEditException.Unsupported()
    val cutInLine = boundaries[after]

    val builder = StringBuilder()
    for (i in 1 until nodes.length()) {
        val node = nodes.getJSONObject(i)
        if (node.has("text") && !node.isNull("text")) builder.append(node.optString("text"))
    }
    val joined = builder.toString()
    val start = joined.indexOf(line.text)
    if (start < 0) throw MeetingEditException.Unsupported()
    val cut = start + cutInLine

    val left = JSONArray().put(copyObject(nodes.getJSONObject(0)))
    val right = JSONArray().put(copyObject(nodes.getJSONObject(0)))
    var remaining = cut
    for (i in 1 until nodes.length()) {
        val node = nodes.getJSONObject(i)
        val part = if (node.has("text") && !node.isNull("text")) node.optString("text") else ""
        when {
            remaining >= part.length -> {
                left.put(copyObject(node))
                remaining -= part.length
            }
            remaining == 0 -> right.put(copyObject(node))
            else -> {
                val head = copyObject(node).put("text", part.substring(0, remaining))
                val tail = copyObject(node).put("text", part.substring(remaining))
                left.put(head)
                right.put(tail)
                remaining = 0
            }
        }
    }
    val resultRight = if (cut < joined.length && !joined[cut].isWhitespace()) {
        right.insertAt(1, JSONObject().put("type", "text").put("text", " "))
    } else {
        right
    }
    return left to resultRight
}

/** UTF-16 start offsets of each grapheme cluster in `text`, plus the end offset. */
internal fun graphemeBoundaries(text: String): List<Int> {
    val iterator = BreakIterator.getCharacterInstance()
    iterator.setText(text)
    val boundaries = mutableListOf<Int>()
    var offset = iterator.first()
    while (offset != BreakIterator.DONE) {
        boundaries += offset
        offset = iterator.next()
    }
    if (boundaries.isEmpty() || boundaries.last() != text.length) boundaries += text.length
    return boundaries
}

// org.json inserts at an index on Android but replaces on the JVM; build the shifted array here.
private fun JSONArray.insertAt(index: Int, value: Any?): JSONArray {
    val result = JSONArray()
    for (i in 0 until length()) {
        if (i == index) result.put(value)
        result.put(get(i))
    }
    if (index >= length()) result.put(value)
    return result
}

private fun JSONArray.dropAt(index: Int): JSONArray {
    val result = JSONArray()
    for (i in 0 until length()) {
        if (i != index) result.put(get(i))
    }
    return result
}

private fun copyObject(value: JSONObject): JSONObject = JSONObject(value.toString())

private fun copyArray(value: JSONArray): JSONArray = JSONArray(value.toString())

private fun parseObject(raw: String): JSONObject? = try {
    JSONTokener(raw).nextValue() as? JSONObject
} catch (_: Exception) {
    null
}

private fun JSONArray.objects(): List<JSONObject> {
    val result = ArrayList<JSONObject>(length())
    for (index in 0 until length()) {
        val item = optJSONObject(index) ?: continue
        result += item
    }
    return result
}
