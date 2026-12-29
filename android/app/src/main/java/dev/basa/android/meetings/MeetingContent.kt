package dev.basa.android.meetings

import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener

/**
 * A saved meeting read back from its page's core document tree: headings with note items,
 * then a "Transcript" toggle whose paragraphs begin with a bold clock.
 */
class MeetingContent internal constructor(
    val sections: List<Section>,
    val transcript: List<Line>,
    val turns: List<Turn>,
    private val uniqueTurns: Map<String, Int>,
    internal val hasTranscriptToggle: Boolean = false,
    internal val hasCitedSources: Boolean = false,
) {
    data class Item(val text: String, val done: Boolean?, val sources: List<Source>)
    data class Source(val clock: String, val href: String)
    data class Section(val title: String, val items: List<Item>)
    data class Line(val clock: String, val speaker: String?, val text: String)
    data class Turn(val block: Int, val body: Int, val paragraph: Int, val id: String?)

    fun target(pageId: String, clock: String, href: String): Int? {
        val prefix = "basa://page/$pageId#"
        if (!href.startsWith(prefix)) return null
        val fragment = href.substring(prefix.length)
        val match = TARGET_FRAGMENT.matchEntire(fragment) ?: return null
        val id = match.groupValues[1]
        val original = match.groupValues[2].toIntOrNull() ?: return null
        val index = uniqueTurns[id] ?: return null
        if (transcript[index].clock != clock) return null
        if (blockId(original - 1, transcript[index].text) != id) return null
        return index
    }

    fun canMerge(index: Int): Boolean {
        val first = turns.getOrNull(index) ?: return false
        val next = turns.getOrNull(index + 1) ?: return false
        return first.block == next.block && first.body == next.body && next.paragraph == first.paragraph + 1
    }

    val preview: String
        get() = (sections.firstOrNull { it.title == "Summary" } ?: sections.firstOrNull())
            ?.items?.firstOrNull()?.text ?: transcript.firstOrNull()?.text.orEmpty()

    val openActions: Int
        get() = sections.sumOf { section -> section.items.count { it.done == false } }

    val speakers: List<String>
        get() = transcript.mapNotNull { it.speaker }.distinct()

    /** To where the transcript reaches. The page does not keep the length of the sound. */
    val minutes: Int
        get() {
            val seconds = (transcript.lastOrNull()?.clock ?: "").split(':')
                .fold(0) { total, part -> total * 60 + (part.toIntOrNull() ?: 0) }
            return seconds / 60 + 1
        }

    private companion object {
        val TARGET_FRAGMENT = Regex("""(?:%5[Ee]|\^)(mt([1-9][0-9]*)-[a-f0-9]{16})""")
    }
}

private val CLOCK_PREFIX = Regex("""^([0-9]{1,12}(?::[0-5][0-9]){1,2})(?=\D|$)""")
private val SOURCE_CLOCK = Regex("""^[0-9]+(?::[0-9]{2}){1,2}$""")

/** Nil when the page is not a meeting. */
fun parseMeeting(docJson: String): MeetingContent? {
    val content = parseMeetingDocument(docJson) ?: return null
    if (content.transcript.isEmpty() && !(content.hasCitedSources && content.hasTranscriptToggle)) return null
    return content
}

/** The document parts of a meeting, even before it has a transcript or cited sources. */
internal fun parseMeetingDocument(docJson: String): MeetingContent? {
    val root = try {
        val value = JSONTokener(docJson).nextValue()
        value as? JSONObject ?: return null
    } catch (_: Exception) {
        return null
    }
    val blocks = (root.optJSONArray("content") ?: JSONArray()).objects().map(::Node)
    val seenIds = mutableSetOf<String>()
    val duplicates = mutableSetOf<String>()
    fun collectIds(node: Node) {
        val id = node.blockId
        if (id != null && !seenIds.add(id)) duplicates.add(id)
        for (child in node.children) collectIds(child)
    }
    for (block in blocks) collectIds(block)

    val sections = mutableListOf<MutableSection>()
    val transcript = mutableListOf<MeetingContent.Line>()
    val turns = mutableListOf<MeetingContent.Turn>()
    val uniqueTurns = mutableMapOf<String, Int>()
    for ((blockIndex, block) in blocks.withIndex()) {
        when {
            block.type == "details" && block.children.firstOrNull()?.plain == "Transcript" -> {
                for ((body, child) in block.children.withIndex()) {
                    if (child.type != "detailsContent") continue
                    for ((offset, paragraph) in child.children.withIndex()) {
                        val id = paragraph.blockId
                        if (paragraph.type != "paragraph") continue
                        val line = meetingLine(paragraph) ?: continue
                        if (id != null && !duplicates.contains(id)) uniqueTurns[id] = transcript.size
                        turns += MeetingContent.Turn(blockIndex, body, offset, id)
                        transcript += line
                    }
                }
            }
            block.type == "heading" -> sections += MutableSection(block.plain, mutableListOf())
            else -> {
                val items = block.items()
                if (items.isEmpty()) continue
                if (sections.isEmpty()) sections += MutableSection("Notes", mutableListOf())
                sections[sections.size - 1].items += items
            }
        }
    }
    sections.removeAll { it.items.isEmpty() }
    val hasTranscriptToggle = blocks.any { it.type == "details" && it.children.firstOrNull()?.plain == "Transcript" }
    val cited = sections.any { section -> section.items.any { it.sources.isNotEmpty() } }
    return MeetingContent(
        sections = sections.map { MeetingContent.Section(it.title, it.items) },
        transcript = transcript,
        turns = turns,
        uniqueTurns = uniqueTurns,
        hasTranscriptToggle = hasTranscriptToggle,
        hasCitedSources = cited,
    )
}

private class MutableSection(val title: String, val items: MutableList<MeetingContent.Item>)

private fun JSONArray.objects(): List<JSONObject> {
    val result = ArrayList<JSONObject>(length())
    for (index in 0 until length()) {
        val item = optJSONObject(index) ?: continue
        result += item
    }
    return result
}

private fun meetingLine(paragraph: Node): MeetingContent.Line? {
    val first = paragraph.children.firstOrNull() ?: return null
    if (first.marks.none { it.type == "bold" }) return null
    val bold = first.text ?: return null
    val match = CLOCK_PREFIX.find(bold) ?: return null
    val clock = match.groupValues[1]
    var speaker = bold.substring(match.range.last + 1).trim()
    if (speaker.isNotEmpty() && speaker[0] in "·-–—:" && speaker.length > 1 && speaker[1].isWhitespace()) {
        speaker = speaker.substring(1).trim()
    }
    val text = paragraph.children.drop(1).joinToString("") { it.plain }.trim()
    return MeetingContent.Line(clock, speaker.ifEmpty { null }, text)
}

private class Node(val json: JSONObject) {
    val type: String = json.optString("type")
    val text: String? = if (json.has("text") && !json.isNull("text")) json.optString("text") else null
    val children: List<Node> = (json.optJSONArray("content") ?: JSONArray()).objects().map(::Node)
    val attrs: JSONObject? = json.optJSONObject("attrs")
    val blockId: String? = attrs?.takeIf { it.has("blockId") && !it.isNull("blockId") }?.optString("blockId")
    val marks: List<Mark> = (json.optJSONArray("marks") ?: JSONArray()).objects().map(::Mark)

    class Mark(val json: JSONObject) {
        val type: String = json.optString("type")
        val attrs: JSONObject? = json.optJSONObject("attrs")
    }

    val plain: String
        get() = when {
            type == "hardBreak" -> " "
            text != null -> text
            else -> children.joinToString("") { it.plain }
        }

    fun append(builder: StringBuilder, sources: MutableList<MeetingContent.Source>) {
        val value = text
        if (value != null) {
            val link = marks.firstOrNull { it.type == "link" }
            val href = link?.attrs?.optString("href").orEmpty()
            if (link != null && href.startsWith("basa://page/") &&
                (SOURCE_CLOCK.matches(value) || href.contains("#%5Emt") || href.contains("#%5emt") || href.contains("#^mt"))
            ) {
                sources += MeetingContent.Source(value, href)
                return
            }
        }
        if (value != null) builder.append(value)
        else if (type == "hardBreak") builder.append(' ')
        else for (child in children) child.append(builder, sources)
    }

    private fun note(nodes: List<Node>): List<MeetingContent.Item> {
        val builder = StringBuilder()
        val sources = mutableListOf<MeetingContent.Source>()
        for (node in nodes) {
            if (builder.isNotEmpty()) builder.append(' ')
            node.append(builder, sources)
        }
        val text = builder.toString().trim()
        if (text.isEmpty() && sources.isEmpty()) return emptyList()
        val done = if (type == "taskItem") {
            val attrs = attrs
            if (attrs != null && attrs.has("checked") && !attrs.isNull("checked")) attrs.optBoolean("checked") else false
        } else {
            null
        }
        return listOf(MeetingContent.Item(text, done, sources))
    }

    fun items(): List<MeetingContent.Item> = when (type) {
        "bulletList", "orderedList", "taskList" -> children.flatMap { it.items() }
        "listItem", "taskItem" -> {
            val own = children.filter { !it.type.endsWith("List") }
            val nested = children.filter { it.type.endsWith("List") }.flatMap { it.items() }
            note(own) + nested
        }
        else -> note(listOf(this))
    }
}
