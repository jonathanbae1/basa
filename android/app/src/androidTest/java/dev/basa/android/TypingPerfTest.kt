package dev.basa.android

import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.io.File
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class TypingPerfTest {
    private val journey = Journey()

    @After
    fun close() = journey.close()

    @Test
    fun fastTypingInALargePageStaysResponsiveAndSaves() {
        requireIsolated()
        journey.launch()
        val pageId = journey.createBlankPage("Perf ${journey.token}")
        journey.openPage(pageId)
        journey.waitForEditorReady()
        journey.waitForEditor("the editor to accept messages") {
            journey.js("typeof window.basa === 'object' && !!document.querySelector('.ProseMirror')") == true
        }
        val baseline = (1..300).joinToString("\n\n") { "Paragraph $it of the long page." } + "\n"
        val insert = JSONObject()
            .put("type", "insertMarkdown")
            .put("pageId", pageId)
            .put("markdown", baseline)
            .toString()
        journey.js(
            """(() => {
              window.__perfInsert = false;
              Promise.resolve(window.basa.receive($insert)).then(
                () => { window.__perfInsert = true; }, () => { window.__perfInsert = true; });
              return true;
            })()""",
        )
        journey.waitForEditor("the 300-paragraph baseline") {
            journey.js("window.__perfInsert === true && !!document.querySelector('.ProseMirror')") == true
        }
        journey.flush()
        journey.waitForEditor("the baseline to save") {
            runCatching { journey.markdown(pageId).contains("Paragraph 300 of the long page.") }.getOrDefault(false)
        }
        val relative = journey.pagePath(pageId)
        val file = File(journey.workspace.root, relative)
        val placed = journey.js(
            """(() => {
              const root = document.querySelector('.ProseMirror');
              if (!root) return false;
              const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
              let last = null;
              for (let node; (node = walker.nextNode());) {
                if (node.data === 'Paragraph 300 of the long page.') last = node;
              }
              if (!last) return false;
              root.focus();
              const selection = window.getSelection();
              const range = document.createRange();
              range.setStart(last, last.data.length);
              range.collapse(true);
              selection.removeAllRanges();
              selection.addRange(range);
              return true;
            })()""",
        )
        assertTrue("could not place the caret in the last paragraph", placed == true)
        val connection = journey.inputConnection()
        val start = System.nanoTime()
        var keys = 0
        val deadline = start + 60_000_000_000L
        while (System.nanoTime() < deadline) {
            journey.onInput(connection) { connection.commitText("x", 1) }
            keys += 1
            Thread.sleep(10)
        }
        val durationMs = (System.nanoTime() - start) / 1_000_000L
        val sentinel = "Z${journey.token.take(5)}"
        journey.onInput(connection) { connection.commitText(sentinel, 1) }
        val lastKey = System.nanoTime()
        var latencyMs = -1L
        while (System.nanoTime() - lastKey < 10_000_000_000L) {
            if (runCatching { file.readText().contains(sentinel) }.getOrDefault(false)) {
                latencyMs = (System.nanoTime() - lastKey) / 1_000_000L
                break
            }
            Thread.sleep(2)
        }
        Log.i("BasaTypingPerf", "keys=$keys durationMs=$durationMs latencyMs=$latencyMs sentinel=$sentinel")
        assertTrue("the final key never reached the file", latencyMs >= 0)
        journey.flush()
        assertTrue("the final text is missing", journey.markdown(pageId).contains(sentinel))
    }
}
