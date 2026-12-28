package dev.basa.android.meetings

import java.io.IOException
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class MeetingSummaryTest {
    private val second = 16_000L

    private fun point(text: String, vararg sources: String): JSONObject = JSONObject()
        .put("text", text)
        .put("sources", JSONArray(sources.toList()))

    private fun response(
        summary: List<JSONObject> = emptyList(),
        decisions: List<JSONObject> = emptyList(),
        actions: List<JSONObject> = emptyList(),
        questions: List<JSONObject> = emptyList(),
    ): String = JSONObject()
        .put("summary", JSONArray(summary))
        .put("decisions", JSONArray(decisions))
        .put("actions", JSONArray(actions))
        .put("questions", JSONArray(questions))
        .toString()

    private fun rowIds(text: String): List<String> =
        Regex("""^\[(SRC\d+)]""", RegexOption.MULTILINE).findAll(text).map { it.groupValues[1] }.toList()

    @Test
    fun anchorsMatchDesktopAcrossLanguagesAndWhitespace() {
        assertEquals("mt2-0201f36241b8014e", blockId(1, "원문"))
        assertEquals("mt1-36eeda0da7b3fb51", blockId(0, " Same\t\nwords "))
        val anchor = source(1, Line(65L * second, "hello  world"))
        assertEquals("mt2-b94d27b9934d3e08", anchor.blockId)
        assertEquals("1:05", anchor.clock)
    }

    @Test
    fun crossGroupIdentifiersAreRejectedAndLeaksDropped() = runBlocking {
        val longLine = Line(0L, "가".repeat(1400))
        val secondLine = Line(second, "두 번째")
        val lines = listOf(longLine, secondLine)
        val calls = ArrayList<Pair<String, String>>()
        val summary = ProviderSummary { rules, text ->
            calls.add(rules to text)
            val ids = rowIds(text)
            if (ids.size == 1) {
                response()
            } else {
                response(
                    summary = listOf(
                        point("두 번째", ids[1]),
                        point("앞 그룹 인용", "SRC1"),
                        point("근거 [SRC3]", ids[1]),
                        point("빈 근거"),
                        point("잘못된 번호", "SRC03"),
                    ),
                )
            }
        }
        val digest = summary.summarize(lines, "ko")
        assertEquals(2, calls.size)
        assertEquals("두 번째", digest.summary)
        assertEquals("", digest.decisions)
        assertEquals("", digest.actions)
        assertEquals("", digest.questions)
        assertEquals(mapOf("두 번째" to listOf(source(1, secondLine))), digest.provenance["Summary"])
        assertEquals(setOf("Summary"), digest.provenance.keys)
        assertTrue(calls.all { !it.second.contains("Transcript:") })
        assertTrue(calls.all { it.second.lines().all { line -> line.matches(Regex("""^\[SRC\d+] .+""")) } })
    }

    @Test
    fun onlyCitedEvidenceSurvivesSuccessiveJoins() = runBlocking {
        val lines = listOf(
            Line(0L, "가".repeat(900)),
            Line(second, "나".repeat(900)),
            Line(2L * second, "짧은 발화 1"),
            Line(3L * second, "짧은 발화 2"),
            Line(4L * second, "짧은 발화 3"),
            Line(5L * second, "짧은 발화 4"),
            Line(6L * second, "짧은 발화 5"),
            Line(7L * second, "짧은 발화 6"),
        )
        val calls = ArrayList<Triple<String, String, String>>()
        val summary = ProviderSummary { rules, text ->
            val ids = rowIds(text)
            calls.add(Triple(rules, text, ids.joinToString(",")))
            when {
                rules.contains("Take notes") -> when {
                    ids == listOf("SRC1") -> response(
                        summary = listOf(
                            point("요약 A1", "SRC1"),
                            point("요약 A2", "SRC1"),
                            point("요약 A3", "SRC1"),
                            point("요약 A4", "SRC1"),
                        ),
                    )
                    else -> response(
                        summary = listOf(
                            point("요약 B1", "SRC2"),
                            point("요약 B2", "SRC3"),
                            point("요약 B3", "SRC4"),
                            point("요약 B4", "SRC5"),
                        ),
                        actions = listOf(point("할 일", "SRC6")),
                    )
                }
                ids.size == 8 -> response(
                    summary = listOf(
                        point("합친 1", "SRC9"),
                        point("합친 2", "SRC10", "SRC11"),
                        point("합친 3", "SRC12"),
                        point("합친 4", "SRC13", "SRC14"),
                        point("합친 5", "SRC15"),
                        point("합친 6", "SRC16"),
                    ),
                )
                else -> response(
                    summary = listOf(point("최종 요약", "SRC20", "SRC18", "SRC20")),
                )
            }
        }
        val digest = summary.summarize(lines, "ko")
        assertEquals("최종 요약", digest.summary)
        assertEquals("할 일", digest.actions)
        assertEquals("", digest.decisions)
        assertEquals("", digest.questions)
        val expected = listOf(source(1, lines[1]), source(2, lines[2]), source(0, lines[0]))
        assertEquals(expected, digest.provenance["Summary"]?.get("최종 요약"))
        assertEquals(listOf(source(5, lines[5])), digest.provenance["Actions"]?.get("할 일"))
        assertTrue(calls.first().first.contains("Korean"))
        assertTrue(calls.first().first.contains("\"sources\""))
        assertEquals("SRC9,SRC10,SRC11,SRC12,SRC13,SRC14,SRC15,SRC16", calls[2].third)
        assertEquals("SRC17,SRC18,SRC19,SRC20,SRC21,SRC22", calls[3].third)
    }

    @Test
    fun invalidMergePreservesOriginalPointsAndStops() = runBlocking {
        val lines = (1..7).map { Line(it * second, "발화 $it") }
        var mergeCalls = 0
        val summary = ProviderSummary { rules, text ->
            if (rules.contains("Take notes")) {
                response(summary = rowIds(text).mapIndexed { index, id -> point("요약 ${index + 1}", id) })
            } else {
                mergeCalls += 1
                response(summary = listOf(point("근거 없는 합침", "SRC99")))
            }
        }
        val digest = summary.summarize(lines, "en")
        assertEquals(1, mergeCalls)
        assertEquals((1..7).joinToString("\n") { "요약 $it" }, digest.summary)
    }

    @Test
    fun malformedStructureAndProviderErrorsAreReported() = runBlocking {
        val lines = listOf(Line(0L, "하나"), Line(second, "둘"))
        assertThrows(SummaryException::class.java) {
            runBlocking { ProviderSummary { _, _ -> """{"summary":[]}""" }.summarize(lines, "ko") }
        }.also { assertEquals(SummaryFailure.INVALID, it.failure) }
        assertThrows(SummaryException::class.java) {
            runBlocking { ProviderSummary { _, _ -> "not json" }.summarize(lines, "ko") }
        }.also { assertEquals(SummaryFailure.INVALID, it.failure) }
        assertThrows(SummaryException::class.java) {
            runBlocking {
                ProviderSummary { _, _ ->
                    response(summary = listOf(JSONObject().put("text", "x").put("sources", JSONArray(listOf(1, 2)))))
                }.summarize(lines, "ko")
            }
        }.also { assertEquals(SummaryFailure.INVALID, it.failure) }
        assertThrows(SummaryException::class.java) {
            runBlocking { ProviderSummary { _, _ -> response() }.summarize(lines, "ko") }
        }.also { assertEquals(SummaryFailure.INVALID, it.failure) }
        assertThrows(SummaryException::class.java) {
            runBlocking { ProviderSummary { _, _ -> response() }.summarize(emptyList(), "ko") }
        }.also { assertEquals(SummaryFailure.EMPTY, it.failure) }

        val offline = IOException("offline")
        val thrown = assertThrows(IOException::class.java) {
            runBlocking { ProviderSummary { _, _ -> throw offline }.summarize(lines, "ko") }
        }
        assertSame(offline, thrown)
    }

    @Test
    fun oversizedRowSplitsWithoutTruncationAndKeepsSource() = runBlocking {
        val text = (1..500).joinToString(" ") { "단어$it" }
        val line = Line(second, text)
        val noteCalls = ArrayList<String>()
        val summary = ProviderSummary { rules, rows ->
            val ids = rowIds(rows)
            if (rules.contains("Take notes")) {
                noteCalls.add(rows)
                response(summary = listOf(point("요약", ids.first())))
            } else {
                response(summary = listOf(point("합친 요약", ids.first())))
            }
        }
        val digest = summary.summarize(listOf(line), "ko")
        val spoken = noteCalls.joinToString(" ") { block ->
            block.lines().joinToString(" ") { lineText -> lineText.substringAfter("] ") }
        }
        assertTrue(noteCalls.size > 1)
        assertEquals(text, spoken)
        assertEquals("합친 요약", digest.summary)
        assertEquals(listOf(source(0, line)), digest.provenance["Summary"]?.get("합친 요약"))

        val korean = "가".repeat(2000)
        val pieces = splitText(korean, 100)
        assertTrue(pieces.size > 1)
        assertEquals(korean, pieces.joinToString(""))
        assertTrue(pieces.all { it.toByteArray(Charsets.UTF_8).size <= 100 })
    }

    @Test
    fun deduplicatesCaseInsensitivelyAndUnionsSources() = runBlocking {
        val lines = listOf(Line(0L, "첫 주제"), Line(65L * second, "hello  world"))
        val summary = ProviderSummary { _, text ->
            val ids = rowIds(text)
            response(
                summary = listOf(point("Hello", ids[0]), point("hello", ids[1])),
                actions = listOf(point("  할   일 \n 지금 ", ids[0])),
            )
        }
        val digest = summary.summarize(lines, "en")
        assertEquals("Hello", digest.summary)
        assertEquals("할 일 지금", digest.actions)
        assertEquals("", digest.decisions)
        assertEquals("", digest.questions)
        assertEquals(listOf(source(0, lines[0]), source(1, lines[1])), digest.provenance["Summary"]?.get("Hello"))
        assertEquals(listOf(source(0, lines[0])), digest.provenance["Actions"]?.get("할 일 지금"))
        assertNull(digest.provenance["Decisions"])
        assertNull(digest.provenance["Open questions"])
    }
}
