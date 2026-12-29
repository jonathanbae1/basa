package dev.basa.android.meetings

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiPageRead

class MeetingPageTest {
    private val clock0 = 0L
    private val clock1 = 16_000L

    private fun transcriptDoc(vararg lines: Pair<String, String>): String {
        val paragraphs = JSONArray()
        for ((index, pair) in lines.withIndex()) {
            val (clock, text) = pair
            paragraphs.put(
                JSONObject()
                    .put("type", "paragraph")
                    .put("attrs", JSONObject().put("blockId", blockId(index, text)))
                    .put(
                        "content",
                        JSONArray()
                            .put(
                                JSONObject().put("type", "text").put("text", clock)
                                    .put("marks", JSONArray().put(JSONObject().put("type", "bold"))),
                            )
                            .put(JSONObject().put("type", "text").put("text", text)),
                    ),
            )
        }
        val summary = JSONObject()
            .put("type", "paragraph")
            .put("content", JSONArray().put(JSONObject().put("type", "text").put("text", "Transcript")))
        val body = JSONObject().put("type", "detailsContent").put("content", paragraphs)
        val toggle = JSONObject()
            .put("type", "details")
            .put("content", JSONArray().put(summary).put(body))
        return JSONObject().put("type", "doc").put("content", JSONArray().put(toggle)).toString()
    }

    private fun draft(
        lines: List<Line>?,
        digest: Digest? = null,
        stale: Boolean = false,
    ) = Draft(
        id = "page-id",
        vaultKey = "vault-key",
        startedMs = 1_700_000_000_000L,
        language = "ko",
        title = "Meeting 2023-11-14 22:13",
        frames = 32_000L,
        lines = lines,
        digest = digest,
        stale = stale,
    )

    @Test
    fun transcriptOnlyEscapesKoreanAndWritesWireFrontMatter() {
        val lines = listOf(
            Line(clock0, "안녕하세요"),
            Line(clock1, "원문 #해시 <태그> 1. 항목 &amp; ~~지우기~~ ==등호== - 시작"),
        )
        val text = markdown(draft(lines))
        assertTrue(text.startsWith("---\nicon: \"📝\"\nmeetingStartedMs: 1700000000000\n---\n"))
        assertTrue(text.contains("**0:00** 안녕하세요 ^mt1-2c68318e35297111"))
        assertTrue(
            text.contains(
                "**0:01** 원문 \\#해시 \\<태그> 1. 항목 \\&amp; \\~\\~지우기\\~\\~ \\=\\=등호\\=\\= - 시작" +
                    " ^mt2-9612e4ee25147bab",
            ),
        )
        assertTrue(text.contains("<details>\n<summary>Transcript</summary>"))
        assertTrue(text.endsWith("</details>\n"))
        assertFalse(text.contains("## Summary"))
        assertFalse(text.contains("basa://page/"))
    }

    @Test
    fun summarySectionsCarryProvenanceLinksAndMarkMissingSourcesUnavailable() {
        val lines = listOf(Line(clock0, "안녕하세요"), Line(clock1, "원문"))
        val original = source(1, lines[1])
        assertEquals("mt2-0201f36241b8014e", original.blockId)
        assertEquals("0:01", original.clock)
        val missing = Source("mt9-ffffffffffffffff", "0:09")
        val digest = Digest(
            summary = "원문\n두 번째 요약",
            decisions = "결정 하나",
            actions = "할 일 하나",
            questions = "",
            provenance = mapOf(
                "Summary" to mapOf(
                    "원문" to listOf(original),
                    "두 번째 요약" to listOf(original, missing),
                ),
                "Decisions" to mapOf("결정 하나" to listOf(original)),
                "Actions" to mapOf("할 일 하나" to listOf(original)),
            ),
        )
        val text = markdown(draft(lines, digest))
        val link = "[0:01](basa://page/page-id#%5Emt2-0201f36241b8014e)"
        assertTrue(text.contains("## Summary\n\n원문 $link\n\n두 번째 요약 $link Source unavailable"))
        assertTrue(text.contains("## Decisions\n\n- 결정 하나 $link"))
        assertTrue(text.contains("## Actions\n\n- [ ] 할 일 하나 $link"))
        assertFalse(text.contains("## Open questions"))
        assertTrue(text.contains("**0:01** 원문 ^mt2-0201f36241b8014e"))
    }

    @Test
    fun staleDigestKeepsSummaryTextButReportsSourcesUnavailable() {
        val lines = listOf(Line(clock0, "안녕하세요"), Line(clock1, "원문"))
        val original = source(1, lines[1])
        val digest = Digest(
            summary = "원문",
            decisions = "",
            actions = "",
            questions = "",
            provenance = mapOf("Summary" to mapOf("원문" to listOf(original))),
        )
        val text = markdown(draft(lines, digest, stale = true))
        assertTrue(text.contains("## Summary\n\n원문 Source unavailable"))
        assertFalse(text.contains("basa://page/"))
    }

    @Test
    fun editedAndDuplicateSummaryLinesGetNoSources() {
        val sameLines = listOf(Line(clock0, "안녕하세요"), Line(clock1, "원문"))
        val edges = source(1, sameLines[1])
        val digest = Digest(
            summary = "원문 수정",
            decisions = "",
            actions = "",
            questions = "",
            provenance = mapOf("Summary" to mapOf("원문" to listOf(edges))),
        )
        val edited = markdown(draft(sameLines, digest))
        assertTrue(edited.contains("## Summary\n\n원문 수정"))
        assertFalse(edited.contains("basa://page/"))
        assertFalse(edited.contains("Source unavailable"))

        val repeated = digest.copy(summary = "원문\n원문")
        val duplicateText = markdown(draft(sameLines, repeated))
        assertTrue(duplicateText.contains("## Summary\n\n원문\n\n원문"))
        assertFalse(duplicateText.contains("basa://page/"))
        assertFalse(duplicateText.contains("Source unavailable"))
    }

    private fun textNode(text: String) = JSONObject().put("type", "text").put("text", text)

    private fun heading(text: String) = JSONObject().put("type", "heading").put("content", JSONArray().put(textNode(text)))

    private fun paragraph(text: String) = JSONObject().put("type", "paragraph").put("content", JSONArray().put(textNode(text)))

    private fun listItem(text: String) = JSONObject().put("type", "listItem").put("content", JSONArray().put(paragraph(text)))

    private fun taskItem(text: String) = JSONObject()
        .put("type", "taskItem")
        .put("attrs", JSONObject().put("checked", false))
        .put("content", JSONArray().put(paragraph(text)))

    private fun sectionDoc(
        summary: String,
        decisions: String,
        actions: String,
    ): String {
        val blocks = JSONArray()
        if (summary.isNotEmpty()) {
            blocks.put(heading("Summary"))
            for (row in summary.split('\n')) blocks.put(paragraph(row))
        }
        if (decisions.isNotEmpty()) {
            blocks.put(heading("Decisions"))
            blocks.put(JSONObject().put("type", "bulletList").put("content", JSONArray().put(listItem(decisions))))
        }
        if (actions.isNotEmpty()) {
            blocks.put(heading("Actions"))
            blocks.put(JSONObject().put("type", "taskList").put("content", JSONArray().put(taskItem(actions))))
        }
        val transcript = JSONObject(transcriptDoc("0:00" to "안녕하세요", "0:01" to "원문"))
        val transcriptBlocks = transcript.getJSONArray("content")
        for (index in 0 until transcriptBlocks.length()) blocks.put(transcriptBlocks.get(index))
        return JSONObject().put("type", "doc").put("content", blocks).toString()
    }
    @Test
    fun matchesDraftRequiresSameTitleAndTranscript() {
        val lines = listOf(Line(clock0, "안녕하세요"), Line(clock1, "원문"))
        val meeting = draft(lines)
        val read = FfiPageRead(
            pageId = "page-id",
            path = "Meeting.md",
            title = "Meeting 2023-11-14 22:13",
            revision = "rev",
            docJson = transcriptDoc("0:00" to "안녕하세요", "0:01" to "원문"),
            readOnly = null,
        )
        assertTrue(matchesDraft(read, meeting))
        assertFalse(matchesDraft(read.copy(title = "Other"), meeting))
        assertFalse(
            matchesDraft(
                read.copy(docJson = transcriptDoc("0:00" to "안녕하세요", "0:01" to "바뀐 원문")),
                meeting,
            ),
        )
        assertFalse(
            matchesDraft(
                read.copy(docJson = transcriptDoc("0:00" to "안녕하세요")),
                meeting,
            ),
        )
    }

    @Test
    fun matchesDraftAcceptsTheTitleTheVaultStores() {
        val lines = listOf(Line(clock0, "원문"))
        fun saved(title: String) = FfiPageRead(
            pageId = "page-id",
            path = "Meeting.md",
            title = title,
            revision = "rev",
            docJson = transcriptDoc("0:00" to "원문"),
            readOnly = null,
        )
        assertTrue(matchesDraft(saved("Weekly sync"), draft(lines).copy(title = " Weekly  sync\t")))
        assertTrue(matchesDraft(saved("Meeting"), draft(lines).copy(title = "  ")))
        assertFalse(matchesDraft(saved("Weekly sync"), draft(lines).copy(title = "Weekly syncs")))
    }

    @Test
    fun matchesDraftRejectsSavedPageMissingEditedSections() {
        val lines = listOf(Line(clock0, "안녕하세요"), Line(clock1, "원문"))
        val digest = Digest(
            summary = "요약",
            decisions = "결정 하나",
            actions = "할 일 하나",
            questions = "",
        )
        val doc = sectionDoc(summary = "요약", decisions = "결정 하나", actions = "할 일 하나")
        val read = FfiPageRead(
            pageId = "page-id",
            path = "Meeting.md",
            title = "Meeting 2023-11-14 22:13",
            revision = "rev",
            docJson = doc,
            readOnly = null,
        )
        assertTrue(matchesDraft(read, draft(lines, digest)))
        assertFalse(matchesDraft(read, draft(lines, digest.copy(summary = "바뀐 요약"))))
        assertFalse(matchesDraft(read, draft(lines, digest.copy(decisions = "결정 둘"))))
        assertFalse(matchesDraft(read, draft(lines, digest.copy(actions = "할 일 둘"))))
        assertFalse(matchesDraft(read, draft(lines, digest.copy(questions = "질문 하나"))))
    }
}
