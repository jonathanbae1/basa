package dev.basa.android

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Types Hangul the way a two-set keyboard does, through the web view's input connection, replacing the syllable
 * being composed with each key and committing it when the next one starts. The page and every write live in the
 * isolated `.test` application's own workspace; the installed app and its data are never cleared or replaced.
 */
@RunWith(AndroidJUnit4::class)
class KoreanTypingTest {
    private val journey = Journey()
    private lateinit var pageId: String
    private lateinit var fixture: String
    private lateinit var expected: String
    private lateinit var baseline: String

    @Before
    fun open() {
        requireIsolated()
        journey.launch()
        fixture = testAsset("typing.md")
        expected = testAsset("typing-expected.md")
        baseline = expected.replace("한글입력", "")
        pageId = journey.createBlankPage("Typing ${journey.token}")
        journey.openPage(pageId)
        journey.waitForEditorReady()
        waitForPositiveViewport()
        insertFixture()
        waitForFixtureDom()
        journey.flush()
        settle(baseline, "the inserted fixture to save")
        Thread.sleep(1500)
        journey.tapEditor(hideKeyboard = true)
    }

    @After
    fun close() = journey.close()

    @Test
    fun hangulKeepsEverySyllableAndIsSaved() {
        assertEquals(
            "the fixture did not start from its canonical body",
            canonical(baseline),
            canonical(journey.markdown(pageId)),
        )
        SPOTS.forEachIndexed { index, (text, offset) ->
            val connection = journey.inputConnection()
            journey.hideKeyboard()
            caret(text, offset)
            type(connection, SYLLABLES, text, offset)
            val want = expectedText(text, offset, "한글입력")
            val occurrences = index + 1
            journey.waitForEditor("a single 한글입력 at “$text”") {
                val state = nodeState(want, occurrences)
                state.getInt("exact") == 1 && state.getInt("total") == occurrences &&
                    selectionAt(want, offset + "한글입력".length)
            }
        }
        journey.flush()
        settle(expected, "the typed body to save")
        assertEquals("the saved Markdown body differs", canonical(expected), canonical(journey.markdown(pageId)))

        leavePage()
        assertEquals("the body changed after leaving", canonical(expected), canonical(journey.markdown(pageId)))
        journey.openPage(pageId)
        journey.waitForEditorReady()
        journey.waitForEditor("the reopened body") {
            journey.js(
                """(() => {
                  const root = document.querySelector('.ProseMirror');
                  if (!root) return false;
                  const text = root.textContent || '';
                  return (text.match(/한글입력/g) || []).length === 7 &&
                    !!root.querySelector('ul li') && !!root.querySelector('table td') &&
                    text.includes('Last line.한글입력') && text.includes('한글입력Type here.');
                })()""",
            ) == true
        }
        assertEquals("the saved body changed after reopening", canonical(expected), canonical(journey.markdown(pageId)))
    }

    private fun canonical(markdown: String): String = markdown.trimEnd('\n')

    private fun insertFixture() {
        val message = JSONObject()
            .put("type", "insertMarkdown")
            .put("pageId", pageId)
            .put("markdown", fixture)
            .toString()
        journey.runOnMain { journey.editor().requestFocus() }
        val started = journey.js(
            """(() => {
              if (typeof window.basa !== 'object' || !window.basa.receive) return false;
              window.__basaInsert = null;
              Promise.resolve(window.basa.receive($message)).then(
                value => { window.__basaInsert = { ok: value }; },
                error => { window.__basaInsert = { error: String((error && error.message) || error) }; },
              );
              return true;
            })()""",
        )
        assertTrue("window.basa.receive is not available", started == true)
        journey.waitForEditor("insertMarkdown to answer") { journey.js("window.__basaInsert") != null }
        val answer = journey.js("window.__basaInsert") as? JSONObject
            ?: error("insertMarkdown did not answer with an object")
        assertEquals("insertMarkdown refused the fixture", true, answer.opt("ok"))
    }

    private fun waitForFixtureDom() {
        journey.waitForEditor("the fixture list and table") {
            journey.js(
                """(() => {
                  const root = document.querySelector('.ProseMirror');
                  if (!root) return false;
                  const items = root.querySelectorAll('ul li');
                  const cells = root.querySelectorAll('table td, table th');
                  const text = root.textContent || '';
                  return items.length === 2 && cells.length >= 6 &&
                    text.includes('List item one') && text.includes('List item two') &&
                    text.includes('Last line.');
                })()""",
            ) == true
        }
    }

    private fun waitForPositiveViewport() {
        journey.waitForEditor("a positive editor viewport") {
            val view = journey.editor()
            view.width > 0 && view.height > 0 && journey.js(
                """(() => {
                  const root = document.querySelector('.ProseMirror');
                  if (!root) return false;
                  const rect = root.getBoundingClientRect();
                  const viewport = window.visualViewport;
                  if (window.innerWidth <= 0 || window.innerHeight <= 0 || rect.width <= 0 || rect.height <= 0) return false;
                  return !viewport || (viewport.width > 0 && viewport.height > 0);
                })()""",
            ) == true
        }
    }

    private fun settle(wanted: String, label: String) {
        journey.waitForEditor(label) {
            runCatching { canonical(journey.markdown(pageId)) == canonical(wanted) }.getOrDefault(false)
        }
    }

    private fun leavePage() {
        journey.js("(() => { if (document.activeElement && document.activeElement.blur) document.activeElement.blur(); return true; })()")
        val view = runCatching { journey.editor() }.getOrNull()
        if (view != null) journey.runOnMain { view.clearFocus() }
        journey.pressBack()
        journey.waitForEditor("Back to leave the page") {
            journey.currentRoute() == dev.basa.android.shell.Route.Home
        }
    }

    private fun caret(text: String, offset: Int) {
        journey.tapEditor(hideKeyboard = true)
        val placed = journey.js(
            """(() => {
              const root = document.querySelector('.ProseMirror');
              if (!root) return false;
              const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
              let seen = 0;
              for (let node; (node = walker.nextNode());) {
                if (node.data !== ${JSONObject.quote(text)}) continue;
                seen += 1;
                if (seen > 1) return false;
                root.focus();
                const view = root.pmViewDesc && root.pmViewDesc.view;
                if (view) {
                  const pos = view.posAtDOM(node, $offset);
                  const Selection = view.state.selection.constructor;
                  if (Selection && typeof Selection.create === 'function') {
                    view.dispatch(view.state.tr.setSelection(Selection.create(view.state.doc, pos)));
                    view.focus();
                    return true;
                  }
                }
                const selection = window.getSelection();
                if (!selection) return false;
                selection.removeAllRanges();
                const range = document.createRange();
                range.setStart(node, $offset);
                range.collapse(true);
                selection.addRange(range);
                return true;
              }
              return false;
            })()""",
        )
        assertTrue("no single text “$text” to place the caret in", placed == true)
        try {
            journey.waitForEditor("the caret in “$text” at $offset") { selectionAt(text, offset) }
        } catch (error: AssertionError) {
            val state = journey.js(
                "JSON.stringify({body: document.querySelector('.ProseMirror')?.textContent?.slice(0, 80), " +
                    "active: document.activeElement?.className, sel: (() => { const s = window.getSelection(); " +
                    "if (!s || !s.rangeCount) return null; const r = s.getRangeAt(0); " +
                    "return {node: r.startContainer.nodeType === 3 ? r.startContainer.data : r.startContainer.textContent, offset: r.startOffset}; })()})",
            )
            throw AssertionError("$error; state=$state", error)
        }
    }

    private fun selectionAt(text: String, offset: Int): Boolean = journey.js(
        """(() => {
          const selection = window.getSelection();
          if (!selection || selection.rangeCount === 0 || !selection.isCollapsed) return false;
          const range = selection.getRangeAt(0);
          const node = range.startContainer;
          if (node.nodeType === 3) return node.data === ${JSONObject.quote(text)} && range.startOffset === $offset;
          return (node.textContent || '') === ${JSONObject.quote(text)};
        })()""",
    ) == true

    private fun type(connection: android.view.inputmethod.InputConnection, syllables: List<List<String>>, text: String, offset: Int) {
        var committed = ""
        for (steps in syllables) {
            for (step in steps) {
                journey.onInput(connection) { connection.setComposingText(step, 1) }
                val current = committed + step
                journey.waitForEditor("composing “$current” at “$text”") {
                    bodyContains(expectedText(text, offset, current))
                }
            }
            val syllable = steps.last()
            journey.onInput(connection) { connection.commitText(syllable, 1) }
            committed += syllable
            val current = expectedText(text, offset, committed)
            try {
                journey.waitForEditor("the committed syllable “$syllable” at “$text”") {
                    selectionAt(current, offset + committed.length)
                }
            } catch (error: AssertionError) {
                val state = journey.js(
                    "JSON.stringify({body: document.querySelector('.ProseMirror')?.textContent?.slice(0, 80), " +
                        "sel: (() => { const s = window.getSelection(); if (!s || !s.rangeCount) return null; " +
                        "const r = s.getRangeAt(0); return {node: r.startContainer.nodeType === 3 ? r.startContainer.data : r.startContainer.textContent, offset: r.startOffset}; })()})",
                )
                throw AssertionError("$error; state=$state", error)
            }
        }
    }

    private fun bodyContains(fragment: String): Boolean = journey.js(
        """(() => {
          const root = document.querySelector('.ProseMirror');
          return !!root && (root.textContent || '').includes(${JSONObject.quote(fragment)});
        })()""",
    ) == true

    private fun nodeState(wanted: String, occurrences: Int): JSONObject {
        val raw = journey.js(
            """(() => {
              const root = document.querySelector('.ProseMirror');
              if (!root) return null;
              const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
              let exact = 0;
              let total = 0;
              for (let node; (node = walker.nextNode());) {
                if (node.data === ${JSONObject.quote(wanted)}) exact += 1;
                const matches = node.data.match(/한글입력/g);
                if (matches) total += matches.length;
              }
              return { exact: exact, total: total };
            })()""",
        )
        return (raw as? JSONObject) ?: JSONObject().put("exact", -1).put("total", -1)
    }

    private fun expectedText(text: String, offset: Int, inserted: String): String =
        text.substring(0, offset) + inserted + text.substring(offset)

    private companion object {
        val SPOTS = listOf(
            "Type here." to 0,
            "First line of text." to 9,
            "Last line." to 10,
            "List item one" to 13,
            "List item two" to 0,
            "One" to 3,
            "Two" to 0,
        )
        val SYLLABLES = listOf(listOf("ㅎ", "하", "한"), listOf("ㄱ", "그", "글"), listOf("ㅇ", "이", "입"), listOf("ㄹ", "려", "력"))
    }
}
