package dev.basa.android.meetings

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class MeetingCorrectionsTest {
    private fun text(value: String, vararg marks: String): JSONObject {
        val node = JSONObject().put("type", "text").put("text", value)
        if (marks.isNotEmpty()) {
            node.put("marks", JSONArray(marks.map { JSONObject().put("type", it) }))
        }
        return node
    }

    private fun linkText(label: String, href: String): JSONObject =
        JSONObject()
            .put("type", "text")
            .put("text", label)
            .put(
                "marks",
                JSONArray().put(JSONObject().put("type", "link").put("attrs", JSONObject().put("href", href))),
            )

    private fun paragraph(blockId: String?, vararg content: JSONObject): JSONObject {
        val node = JSONObject().put("type", "paragraph")
        if (blockId != null) node.put("attrs", JSONObject().put("blockId", blockId))
        node.put("content", JSONArray(content.toList()))
        return node
    }

    private fun toggle(vararg paragraphs: JSONObject): JSONObject {
        val summary = paragraph(null, text("Transcript"))
        val body = JSONObject().put("type", "detailsContent").put("content", JSONArray(paragraphs.toList()))
        return JSONObject().put("type", "details").put("content", JSONArray().put(summary).put(body))
    }

    private fun doc(vararg blocks: JSONObject): String =
        JSONObject().put("type", "doc").put("content", JSONArray(blocks.toList())).toString()

    private fun heading(title: String): JSONObject =
        JSONObject().put("type", "heading").put("content", JSONArray().put(text(title)))

    private fun collectBlockIds(node: Any, into: MutableList<String>) {
        when (node) {
            is JSONObject -> {
                val attrs = node.optJSONObject("attrs")
                if (attrs != null && attrs.has("blockId")) into += attrs.optString("blockId")
                val content = node.optJSONArray("content")
                if (content != null) for (i in 0 until content.length()) collectBlockIds(content.get(i), into)
            }
            is JSONArray -> for (i in 0 until node.length()) collectBlockIds(node.get(i), into)
        }
    }

    @Test
    fun splitKeepsMarksClockPrefixAndSingleBlockId() {
        val id = blockId(0, "안녕 team")
        val original = paragraph(
            id,
            text("0:01 Mi", "bold"),
            text("안녕 ", "bold"),
            text("team", "italic"),
        )
        val blocks = listOf(toggle(original))
        val content = parseMeeting(doc(*blocks.toTypedArray()))!!
        assertEquals("0:01", content.transcript[0].clock)
        assertEquals("Mi", content.transcript[0].speaker)
        assertEquals("안녕 team", content.transcript[0].text)

        val updated = edited(blocks, content, 0, Change.Split(3))
        val details = updated.getValue(0)
        val paragraphs = details.getJSONArray("content").getJSONObject(1).getJSONArray("content")
        assertEquals(2, paragraphs.length())

        val left = paragraphs.getJSONObject(0)
        assertEquals(id, left.getJSONObject("attrs").getString("blockId"))
        val leftNodes = left.getJSONArray("content")
        assertEquals(2, leftNodes.length())
        assertEquals("0:01 Mi", leftNodes.getJSONObject(0).getString("text"))
        assertEquals("안녕 ", leftNodes.getJSONObject(1).getString("text"))
        assertEquals("bold", leftNodes.getJSONObject(1).getJSONArray("marks").getJSONObject(0).getString("type"))

        val right = paragraphs.getJSONObject(1)
        assertFalse(right.has("attrs"))
        val rightNodes = right.getJSONArray("content")
        assertEquals(3, rightNodes.length())
        assertEquals("0:01 Mi", rightNodes.getJSONObject(0).getString("text"))
        assertEquals("text", rightNodes.getJSONObject(1).getString("type"))
        assertEquals(" ", rightNodes.getJSONObject(1).getString("text"))
        assertEquals("team", rightNodes.getJSONObject(2).getString("text"))
        assertEquals("italic", rightNodes.getJSONObject(2).getJSONArray("marks").getJSONObject(0).getString("type"))

        val ids = mutableListOf<String>()
        collectBlockIds(details, ids)
        assertEquals(listOf(id), ids)
        // The input tree is never mutated.
        assertEquals(1, blocks[0].getJSONArray("content").getJSONObject(1).getJSONArray("content").length())
    }

    @Test
    fun splitAtBoundaryDoesNotDuplicateLeadingSpace() {
        val original = paragraph(
            blockId(0, "안녕 team"),
            text("0:01 Mi", "bold"),
            text("안녕 ", "bold"),
            text("team", "italic"),
        )
        val blocks = listOf(toggle(original))
        val content = parseMeeting(doc(*blocks.toTypedArray()))!!
        val updated = edited(blocks, content, 0, Change.Split(2))
        val paragraphs = updated.getValue(0).getJSONArray("content").getJSONObject(1).getJSONArray("content")
        val rightNodes = paragraphs.getJSONObject(1).getJSONArray("content")
        assertEquals(3, rightNodes.length())
        assertEquals("0:01 Mi", rightNodes.getJSONObject(0).getString("text"))
        assertEquals(" ", rightNodes.getJSONObject(1).getString("text"))
        assertEquals("bold", rightNodes.getJSONObject(1).getJSONArray("marks").getJSONObject(0).getString("type"))
        assertEquals("team", rightNodes.getJSONObject(2).getString("text"))
    }

    @Test
    fun splitRejectsFormattedNonTextBody() {
        val original = paragraph(
            blockId(0, "안녕 team"),
            text("0:01 Mi", "bold"),
            JSONObject().put("type", "mention").put("content", JSONArray().put(text("team"))),
        )
        val blocks = listOf(toggle(original))
        val content = parseMeeting(doc(*blocks.toTypedArray()))!!
        assertThrows(MeetingEditException.Unsupported::class.java) {
            edited(blocks, content, 0, Change.Split(2))
        }
    }

    @Test
    fun mergeKeepsFirstSpeakerSecondClockAndUntouchedCheckedTask() {
        val firstId = blockId(0, "안녕 ")
        val secondId = blockId(1, "team")
        val first = paragraph(firstId, text("0:01 Mi", "bold"), text("안녕 "))
        val second = paragraph(secondId, text("0:05 Jo", "bold"), text("team"))
        val taskList = JSONObject().put("type", "taskList").put(
            "content",
            JSONArray().put(
                JSONObject().put("type", "taskItem").put("attrs", JSONObject().put("checked", true))
                    .put("content", JSONArray().put(paragraph(null, text("할 일")))),
            ),
        )
        val blocks = listOf(toggle(first, second), taskList)
        val content = parseMeeting(doc(*blocks.toTypedArray()))!!
        assertEquals(2, content.transcript.size)
        assertEquals(0, content.openActions)

        val updated = edited(blocks, content, 0, Change.MergeNext)
        assertFalse(updated.containsKey(1))
        val details = updated.getValue(0)
        val paragraphs = details.getJSONArray("content").getJSONObject(1).getJSONArray("content")
        assertEquals(1, paragraphs.length())
        val merged = paragraphs.getJSONObject(0)
        assertEquals(firstId, merged.getJSONObject("attrs").getString("blockId"))
        val nodes = merged.getJSONArray("content")
        assertEquals(5, nodes.length())
        assertEquals("0:01 Mi", nodes.getJSONObject(0).getString("text"))
        assertEquals("안녕 ", nodes.getJSONObject(1).getString("text"))
        assertEquals(" ", nodes.getJSONObject(2).getString("text"))
        assertEquals("0:05", nodes.getJSONObject(3).getString("text"))
        assertEquals("bold", nodes.getJSONObject(3).getJSONArray("marks").getJSONObject(0).getString("type"))
        assertEquals("team", nodes.getJSONObject(4).getString("text"))

        // The untouched task list keeps its checked state in the original and in the written document.
        val task = blocks[1].getJSONArray("content").getJSONObject(0)
        assertTrue(task.getJSONObject("attrs").getBoolean("checked"))
        val reparsed = parseMeeting(doc(details, blocks[1]))!!
        assertEquals(1, reparsed.transcript.size)
        assertEquals("0:01", reparsed.transcript[0].clock)
        assertEquals("Mi", reparsed.transcript[0].speaker)
        val taskItem = reparsed.sections.flatMap { it.items }.first { it.text == "할 일" }
        assertEquals(true, taskItem.done)

        assertTrue(content.canMerge(0))
    }

    @Test
    fun renameAllChangesOnlyExactSpeakerMatchesAndPreservesClocks() {
        val first = paragraph(blockId(0, "a"), text("0:01 Mi", "bold"), text(" one"))
        val second = paragraph(blockId(1, "b"), text("0:03 Mi", "bold"), text(" two"))
        val third = paragraph(blockId(2, "c"), text("0:05 Jo", "bold"), text(" three"))
        val blocks = listOf(toggle(first, second, third))
        val content = parseMeeting(doc(*blocks.toTypedArray()))!!

        val renamed = edited(blocks, content, 0, Change.Rename("  Mina  ", all = true))
        val paragraphs = renamed.getValue(0).getJSONArray("content").getJSONObject(1).getJSONArray("content")
        assertEquals("0:01 Mina", paragraphs.getJSONObject(0).getJSONArray("content").getJSONObject(0).getString("text"))
        assertEquals("0:03 Mina", paragraphs.getJSONObject(1).getJSONArray("content").getJSONObject(0).getString("text"))
        assertEquals("0:05 Jo", paragraphs.getJSONObject(2).getJSONArray("content").getJSONObject(0).getString("text"))

        val cleared = edited(blocks, content, 2, Change.Rename("", all = false))
        val clearedParagraph = cleared.getValue(0).getJSONArray("content").getJSONObject(1)
            .getJSONArray("content").getJSONObject(2)
        assertEquals("0:05", clearedParagraph.getJSONArray("content").getJSONObject(0).getString("text"))

        assertThrows(MeetingEditException.InvalidName::class.java) {
            edited(blocks, content, 0, Change.Rename("Mi\nJo", all = false))
        }
    }

    @Test
    fun targetResolvesOnlyUniqueBlockIdsWithMatchingClockAndPage() {
        val id = blockId(0, "원문")
        val transcript = paragraph(id, text("0:01 Mi", "bold"), text("원문"))
        val blocks = listOf(toggle(transcript))
        val content = parseMeeting(doc(*blocks.toTypedArray()))!!
        val href = "basa://page/page-id#%5E$id"
        assertEquals(0, content.target("page-id", "0:01", href))
        assertEquals(0, content.target("page-id", "0:01", "basa://page/page-id#%5e$id"))
        assertEquals(0, content.target("page-id", "0:01", "basa://page/page-id#^$id"))
        assertNull(content.target("other-page", "0:01", href))
        assertNull(content.target("page-id", "0:02", href))

        // The same block id outside the transcript toggle makes the reference ambiguous everywhere.
        val duplicateOutside = doc(toggle(transcript), paragraph(id, text("not a turn")))
        val ambiguous = parseMeeting(duplicateOutside)!!
        assertNull(ambiguous.target("page-id", "0:01", href))

        val duplicateInside = doc(toggle(transcript, transcript))
        val doubled = parseMeeting(duplicateInside)!!
        assertEquals(2, doubled.transcript.size)
        assertNull(doubled.target("page-id", "0:01", href))
    }

    @Test
    fun parseReadsSectionsTasksSourcesAndStripsSourceLabels() {
        val id = blockId(0, "원문")
        val href = "basa://page/page-id#%5E$id"
        val summary = paragraph(null, text("결정"), linkText("0:01", href))
        val tasks = JSONObject().put("type", "taskList").put(
            "content",
            JSONArray()
                .put(
                    JSONObject().put("type", "taskItem").put("attrs", JSONObject().put("checked", false))
                        .put("content", JSONArray().put(paragraph(null, text("열린 일")))),
                )
                .put(
                    JSONObject().put("type", "taskItem").put("attrs", JSONObject().put("checked", true))
                        .put("content", JSONArray().put(paragraph(null, text("끝난 일")))),
                ),
        )
        val document = doc(
            heading("Summary"),
            summary,
            heading("Actions"),
            tasks,
            heading("Empty"),
            toggle(paragraph(id, text("1:05 Mi", "bold"), text("원문"))),
        )
        val content = parseMeeting(document)
        assertNotNull(content)
        content!!
        assertEquals(listOf("Summary", "Actions"), content.sections.map { it.title })
        val item = content.sections[0].items[0]
        assertEquals("결정", item.text)
        assertEquals(1, item.sources.size)
        assertEquals("0:01", item.sources[0].clock)
        assertEquals(href, item.sources[0].href)
        assertNull(item.done)
        val actions = content.sections[1].items
        assertEquals(false, actions[0].done)
        assertEquals(true, actions[1].done)
        assertEquals(1, content.openActions)
        assertEquals("결정", content.preview)
        assertEquals(listOf("Mi"), content.speakers)
        assertEquals(2, content.minutes)
        assertEquals("원문", content.transcript[0].text)
    }

    @Test
    fun parseRejectsPagesWithoutTranscriptOrCitedSources() {
        assertNull(parseMeeting(doc()))
        assertNull(parseMeeting(doc(heading("Summary"), paragraph(null, text("just a note")))))
        val cited = parseMeeting(
            doc(
                heading("Summary"),
                paragraph(null, text("결정"), linkText("0:01", "basa://page/page-id#%5Emt1-0201f36241b8014e")),
                toggle(),
            ),
        )
        assertNotNull(cited)
        assertEquals(0, cited!!.transcript.size)
        assertEquals(1, cited.sections[0].items[0].sources.size)
    }
}
