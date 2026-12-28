package dev.basa.android

import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.basa.android.app.BasaApplication
import dev.basa.android.app.MainActivity
import dev.basa.android.app.Workspace
import dev.basa.android.app.newPageId
import dev.basa.android.editor.EditorWebView
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.json.JSONTokener
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Types Hangul the way a two-set keyboard does: through the web view's input connection, replacing the syllable being composed
 * with each key and committing it when the next one starts.
 */
@RunWith(AndroidJUnit4::class)
class KoreanTypingTest {
    private lateinit var app: BasaApplication
    private lateinit var workspace: Workspace
    private lateinit var pageId: String
    private lateinit var scenario: ActivityScenario<MainActivity>
    private lateinit var view: EditorWebView

    @Before
    fun open() {
        scenario = ActivityScenario.launch(MainActivity::class.java)
        scenario.onActivity { activity -> app = activity.application as BasaApplication }
        workspace = runBlocking { app.awaitWorkspace() }
        pageId = newPageId()
        val created = runBlocking {
            workspace.perform { vault ->
                vault.capture(pageId, "Typing test", CONTENT, false, System.currentTimeMillis().toDouble(), null)
            }
        }
        assertTrue("the page was not created", created)
        runBlocking { workspace.refresh() }
        scenario.onActivity { workspace.navigator.open(pageId) }
        eventually("the page to open") {
            scenario.onActivity { activity -> find(activity.window.decorView)?.let { view = it } }
            ::view.isInitialized && workspace.editorPageId == pageId &&
                js("!!document.querySelector('.ProseMirror')?.textContent.includes('Last line.')") == true
        }
        // A tap on the page does this; without it the page takes no text.
        scenario.onActivity { assertTrue("the page took no focus", view.requestFocus()) }
    }

    @After
    fun close() = scenario.close()

    @Test
    fun aPlainBoxTakesHangul() {
        js("(() => { const box = document.createElement('textarea'); box.id = 'plain'; document.body.prepend(box); box.focus(); })()")
        Thread.sleep(300)
        type(SYLLABLES)
        assertEquals("한글입력", js("document.getElementById('plain').value"))
    }

    @Test
    fun hangulKeepsEverySyllableAndIsSaved() {
        val spots = listOf("Type here." to 0, "First line of text." to 0, "Last line." to 0)
        for ((text, offset) in spots) {
            caret(text, offset)
            type(SYLLABLES)
        }
        for ((text, offset) in spots) {
            val expected = text.substring(0, offset) + "한글입력" + text.substring(offset)
            eventually("“$expected” on disk") {
                runBlocking { workspace.perform { it.pageMarkdown(pageId) } }.contains(expected)
            }
        }
    }

    private fun type(syllables: List<List<String>>) {
        val connection = connection()
        for (steps in syllables) {
            for (step in steps) {
                connection.setComposingText(step, 1)
                Thread.sleep(60)
            }
            connection.commitText(steps.last(), 1)
            Thread.sleep(40)
        }
    }

    private fun connection(): InputConnection {
        val made = CompletableFuture<InputConnection?>()
        view.post { made.complete(view.onCreateInputConnection(EditorInfo())) }
        return checkNotNull(made.get(5, TimeUnit.SECONDS)) { "The web view has nothing to type into." }
    }

    private fun caret(text: String, offset: Int) {
        val found = js(
            """(() => {
              const root = document.querySelector('.ProseMirror');
              const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
              for (let node; (node = walker.nextNode());) {
                if (node.data !== ${JSONObject.quote(text)}) continue;
                root.focus();
                getSelection().collapse(node, $offset);
                return true;
              }
              return false;
            })()""",
        )
        assertTrue("no text “$text”", found == true)
        Thread.sleep(300)
    }

    private fun js(script: String): Any? {
        val answer = CompletableFuture<String>()
        view.post { view.evaluateJavascript(script) { answer.complete(it) } }
        return JSONTokener(answer.get(10, TimeUnit.SECONDS)).nextValue()
    }

    private fun find(root: View): EditorWebView? = when (root) {
        is EditorWebView -> root
        is ViewGroup -> (0 until root.childCount).firstNotNullOfOrNull { find(root.getChildAt(it)) }
        else -> null
    }

    private fun eventually(what: String, check: () -> Boolean) {
        val end = System.currentTimeMillis() + 15_000
        while (!check()) {
            assertTrue("Timed out waiting for $what", System.currentTimeMillis() < end)
            Thread.sleep(100)
        }
    }

    private companion object {
        const val CONTENT = "Type here.\nFirst line of text.\nLast line."
        val SYLLABLES = listOf(listOf("ㅎ", "하", "한"), listOf("ㄱ", "그", "글"), listOf("ㅇ", "이", "입"), listOf("ㄹ", "려", "력"))
    }
}
